// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! Surface management, bounded output buffer pool, and frame lifetime tracking.

use crate::abi::*;
use crate::vulkan::{
    image_gpu_eligible, DmabufSlotTarget, OffscreenTarget, OpaqueFdSlotTarget, VulkanContext,
    VulkanPipelineFoundation, MAX_GPU_BG_RECTS, MAX_GPU_IMAGES, MAX_GPU_MASKS_PER_FRAME,
    MAX_GPU_MASK_BYTES,
};
use ash::vk;
use std::collections::{HashMap, VecDeque};
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub const DEFAULT_MAX_BUFFER_POOL: usize = AT_DEFAULT_MAX_BUFFER_POOL as usize;
const MAX_FRAME_BYTES: usize = AT_MAX_FRAME_BYTES as usize;
const MAX_DAMAGE_BYTES: usize = 1024 * 1024;
const MAX_CARRIED_DAMAGE_RECTS: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AllocationKey {
    pub surface_id: u64,
    pub slot_index: u32,
    pub resize_generation: u64,
}

#[derive(Default, Debug)]
pub struct RendererAccounting {
    pub active_surfaces: AtomicU32,
    pub open_fds: AtomicU32,
    pub host_bytes_allocated: AtomicU64,
    pub original_upload_bytes: AtomicU64,
    pub resource_host_bytes: AtomicU64,
}

pub fn validate_slot_transition(from: AtSlotState, to: AtSlotState) -> Result<AtSlotState, AtResult> {
    let valid = match (from, to) {
        (a, b) if a == b => true,
        (AtSlotState::Free, AtSlotState::VkRecording)
        | (AtSlotState::VkReacquired, AtSlotState::VkRecording) => true,
        (AtSlotState::VkRecording, AtSlotState::VkSubmitted)
        | (AtSlotState::VkRecording, AtSlotState::ProducerReady)
        | (AtSlotState::VkRecording, AtSlotState::Free)
        | (AtSlotState::VkRecording, AtSlotState::Quarantined) => true,
        (AtSlotState::VkSubmitted, AtSlotState::ProducerReady)
        | (AtSlotState::VkSubmitted, AtSlotState::Quarantined) => true,
        (AtSlotState::ProducerReady, AtSlotState::Exported)
        | (AtSlotState::ProducerReady, AtSlotState::GdkLeased)
        | (AtSlotState::ProducerReady, AtSlotState::Free) => true,
        (AtSlotState::Exported, AtSlotState::GlWaitQueued)
        | (AtSlotState::Exported, AtSlotState::GdkLeased)
        | (AtSlotState::Exported, AtSlotState::ConsumerRetiring)
        | (AtSlotState::Exported, AtSlotState::Free)
        | (AtSlotState::Exported, AtSlotState::VkReacquired) => true,
        (AtSlotState::GlWaitQueued, AtSlotState::GdkLeased)
        | (AtSlotState::GlWaitQueued, AtSlotState::ConsumerRetiring)
        | (AtSlotState::GlWaitQueued, AtSlotState::Free) => true,
        (AtSlotState::GdkLeased, AtSlotState::ConsumerRetiring)
        | (AtSlotState::GdkLeased, AtSlotState::Free)
        | (AtSlotState::GdkLeased, AtSlotState::VkReacquired) => true,
        (AtSlotState::ConsumerRetiring, AtSlotState::VkReacquired)
        | (AtSlotState::ConsumerRetiring, AtSlotState::Free) => true,
        (AtSlotState::VkReacquired, AtSlotState::Free)
        | (AtSlotState::VkReacquired, AtSlotState::Quarantined) => true,
        (AtSlotState::Quarantined, AtSlotState::Free) => true,
        _ => false,
    };
    if valid {
        Ok(to)
    } else {
        Err(AtResult::InvalidArgument)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredGlyph {
    pub width: u32,
    pub height: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub format: AtGlyphFormat,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredImage {
    pub revision: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: AtPixelFormat,
    pub data: Vec<u8>,
}

#[derive(Default, Debug)]
pub struct ResourceStore {
    pub glyphs: HashMap<(AtResourceId, u32), StoredGlyph>,
    pub images: HashMap<AtResourceId, StoredImage>,
}

impl ResourceStore {
    pub fn total_host_bytes(&self) -> u64 {
        let glyph_bytes: u64 = self.glyphs.values().map(|g| g.data.len() as u64).sum();
        let image_bytes: u64 = self.images.values().map(|i| i.data.len() as u64).sum();
        glyph_bytes.saturating_add(image_bytes)
    }
}

#[derive(Debug)]
pub struct PendingConsumerSync {
    pub sync_kind: AtSyncHandleKind,
    pub sync_fd: Option<OwnedFd>,
    pub cancelled: bool,
}

#[derive(Debug)]
pub struct SurfaceSlot {
    pub key: AllocationKey,
    pub allocation_generation: u64,
    pub import_generation: u64,
    pub state: AtSlotState,
    pub allocated: bool,
    pub width: u32,
    pub height: u32,
    pub sequence: u64,
    pub lease_id: u64,
    pub memory_data: Option<Vec<u8>>,
    pub rendered_via_opaque_fd: bool,
    pub rendered_via_dmabuf: bool,
    pub damage_rects: Vec<AtRect>,
    pub full_damage: bool,
    pub host_bytes: u64,
    pub device_bytes: u64,
    pub pending_consumer_sync: Option<PendingConsumerSync>,
}

#[derive(Debug)]
pub struct SurfacePoolState {
    pub surface_id: u64,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub resize_generation: u64,
    pub sequence_counter: u64,
    pub lease_counter: u64,
    pub max_buffers: usize,
    pub slots: Vec<SurfaceSlot>,
    pub ready_queue: VecDeque<usize>,
    pub active_leases: u32,
    pub coalesced_frames: u32,
    pub dropped_frames: u32,
    pub full_redraw_fallbacks: u32,
    pub open_fds: u32,
    pub host_bytes_allocated: u64,
    pub device_bytes_allocated: u64,
    pub old_generation_bytes_retained: u64,
    pub live_lease_ids: Vec<u64>,
    pub destroyed: bool,
}

impl SurfacePoolState {
    fn is_leased_state(state: AtSlotState) -> bool {
        matches!(
            state,
            AtSlotState::Exported
                | AtSlotState::GlWaitQueued
                | AtSlotState::GdkLeased
                | AtSlotState::ConsumerRetiring
        )
    }

    fn release_lease_id(&mut self, lease_id: u64) {
        if let Some(pos) = self.live_lease_ids.iter().position(|id| *id == lease_id) {
            self.live_lease_ids.swap_remove(pos);
        }
    }

    fn slot_mut_matching(
        &mut self,
        surface_id: u64,
        slot_index: u32,
        resize_generation: u64,
        allocation_generation: u64,
        lease_id: u64,
    ) -> Option<&mut SurfaceSlot> {
        if self.surface_id != surface_id {
            return None;
        }
        let slot = self.slots.get_mut(slot_index as usize)?;
        if slot.key.surface_id == surface_id
            && slot.key.slot_index == slot_index
            && slot.key.resize_generation == resize_generation
            && slot.allocation_generation == allocation_generation
            && slot.lease_id == lease_id
        {
            Some(slot)
        } else {
            None
        }
    }
}

pub struct Surface {
    pub surface_id: u64,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub resize_generation: u64,
    pub sequence_counter: u64,
    pub max_buffers: usize,
    pub flags: u32,
    pub use_opaque_fd: bool,
    pub require_opaque_fd: bool,
    pub use_dmabuf: bool,
    pub require_dmabuf: bool,
    pub require_vulkan: bool,
    pub strict_no_backend_fallback: bool,
    pub strict_no_transport_fallback: bool,
    pub pool: Arc<Mutex<SurfacePoolState>>,
    pub accounting: Arc<RendererAccounting>,
    pub vulkan_pipeline: Option<VulkanPipelineFoundation>,
    pub vulkan_target: Option<OffscreenTarget>,
    pub opaque_fd_targets: [Option<OpaqueFdSlotTarget>; DEFAULT_MAX_BUFFER_POOL],
    pub retired_opaque_targets: Vec<(u64, OpaqueFdSlotTarget)>,
    pub dmabuf_targets: [Option<DmabufSlotTarget>; DEFAULT_MAX_BUFFER_POOL],
    pub retired_dmabuf_targets: Vec<(u64, DmabufSlotTarget)>,
    pub retired_pipelines: Vec<VulkanPipelineFoundation>,
    pub resources: Arc<RwLock<ResourceStore>>,
    pub shared_route_policy: Option<Arc<RwLock<AtRoutePolicy>>>,
    pub last_observed_policy: Option<AtRoutePolicy>,
    pending_producer_syncs: [Option<OwnedFd>; DEFAULT_MAX_BUFFER_POOL],
}

fn take_slot_pending_consumer_sync(
    pool: &Mutex<SurfacePoolState>,
    accounting: &RendererAccounting,
    slot: usize,
) -> Option<(AtSyncHandleKind, OwnedFd)> {
    let sync = {
        let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
        guard.slots.get_mut(slot)?.pending_consumer_sync.take()?
    };
    let fd = sync.sync_fd?;
    accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
    {
        let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
        guard.open_fds = guard.open_fds.saturating_sub(1);
    }
    if sync.cancelled {
        None
    } else {
        Some((sync.sync_kind, fd))
    }
}

fn frame_size(extent: AtExtent) -> Result<usize, AtResult> {
    if extent.width == 0 || extent.height == 0 {
        return Err(AtResult::InvalidArgument);
    }
    let stride = extent
        .width
        .checked_mul(4)
        .ok_or(AtResult::InvalidArgument)?;
    let size = usize::try_from(stride)
        .ok()
        .and_then(|stride| stride.checked_mul(extent.height as usize))
        .ok_or(AtResult::InvalidArgument)?;
    if size > MAX_FRAME_BYTES {
        return Err(AtResult::InvalidArgument);
    }
    Ok(size)
}

fn zeroed_frame(size: usize) -> Result<Vec<u8>, AtResult> {
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(size)
        .map_err(|_| AtResult::OutOfMemory)?;
    pixels.resize(size, 0);
    Ok(pixels)
}

impl Surface {
    pub fn new(
        desc: &AtSurfaceDesc,
        preferred_device: Option<&str>,
        require_vulkan: bool,
        resources: Arc<RwLock<ResourceStore>>,
    ) -> Result<Self, AtResult> {
        let ctx = if require_vulkan {
            match VulkanContext::new(preferred_device) {
                Ok(c) => Some(Arc::new(c)),
                Err(e) => return Err(e),
            }
        } else {
            VulkanContext::new(preferred_device).ok().map(Arc::new)
        };
        Self::new_for_renderer(
            desc,
            ctx,
            require_vulkan,
            false,
            false,
            false,
            false,
            false,
            false,
            resources,
            Arc::new(RendererAccounting::default()),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_for_renderer(
        desc: &AtSurfaceDesc,
        vulkan_context: Option<Arc<VulkanContext>>,
        require_vulkan: bool,
        use_opaque_fd: bool,
        require_opaque_fd: bool,
        use_dmabuf: bool,
        require_dmabuf: bool,
        strict_no_backend_fallback: bool,
        strict_no_transport_fallback: bool,
        resources: Arc<RwLock<ResourceStore>>,
        accounting: Arc<RendererAccounting>,
    ) -> Result<Self, AtResult> {
        let _size = frame_size(desc.initial_extent)?;
        let max_buffers = if desc.max_buffer_count == 0 {
            DEFAULT_MAX_BUFFER_POOL
        } else {
            (desc.max_buffer_count as usize).min(DEFAULT_MAX_BUFFER_POOL)
        };

        let mut slots = Vec::new();
        slots
            .try_reserve_exact(max_buffers)
            .map_err(|_| AtResult::OutOfMemory)?;
        // W3: Lazy 3-slot pool — slots start Free and unallocated until first submit.
        for i in 0..max_buffers {
            slots.push(SurfaceSlot {
                key: AllocationKey {
                    surface_id: desc.surface_id,
                    slot_index: i as u32,
                    resize_generation: 1,
                },
                allocation_generation: 0,
                import_generation: 0,
                state: AtSlotState::Free,
                allocated: false,
                width: desc.initial_extent.width,
                height: desc.initial_extent.height,
                sequence: 0,
                lease_id: 0,
                memory_data: None,
                rendered_via_opaque_fd: false,
                rendered_via_dmabuf: false,
                damage_rects: Vec::new(),
                full_damage: false,
                host_bytes: 0,
                device_bytes: 0,
                pending_consumer_sync: None,
            });
        }

        // Capability flags come from physical-device queries, so the ACTIVE
        // transport is decided before any logical device or pipeline exists.
        let (opaque_fd_capable, dmabuf_capable) = match vulkan_context.as_ref() {
            Some(ctx) if !ctx.is_accelerated_halted() => (
                ctx.has_ext_memory_fd
                    && ctx.has_ext_semaphore_fd
                    && ctx.has_bidirectional_binary_semaphore
                    && ctx.external_image_format_supported,
                ctx.dmabuf_supported,
            ),
            _ => (false, false),
        };
        if (require_opaque_fd && !opaque_fd_capable) || (require_dmabuf && !dmabuf_capable) {
            return Err(AtResult::Unsupported);
        }
        // Auto route prefers DMA-BUF over opaque-FD over memory.
        let active_dmabuf = use_dmabuf && dmabuf_capable;
        let active_opaque_fd = use_opaque_fd && opaque_fd_capable && !active_dmabuf;
        let memory_only_transport = !active_dmabuf && !active_opaque_fd;

        // The NVIDIA proprietary stack shares glcore between its GL and Vulkan
        // drivers; fence teardown on a memory-transport surface can crash while
        // a GL context coexists in the process. Demote to host composition in
        // that combination (a preferred_device override pins the GPU back in).
        let nvidia_demotion = memory_only_transport
            && vulkan_context.as_ref().is_some_and(|ctx| ctx.is_nvidia_device());
        let mut vulkan_pipeline = vulkan_context.and_then(|ctx| {
            if nvidia_demotion {
                None
            } else {
                VulkanPipelineFoundation::from_context(ctx, AtPixelFormat::Rgba8).ok()
            }
        });
        if nvidia_demotion {
            eprintln!(
                "ARXANT renderer: composing memory transport on the host (NVIDIA Vulkan demoted; \
                 concurrent GL contexts can crash libnvidia-glcore fence teardown)"
            );
        }
        let vulkan_target = vulkan_pipeline.as_ref().and_then(|pipeline| {
            pipeline
                .create_target(desc.initial_extent.width, desc.initial_extent.height)
                .ok()
        });
        if vulkan_target.is_none() {
            if require_vulkan && !nvidia_demotion {
                return Err(AtResult::Unsupported);
            }
            vulkan_pipeline = None;
        }

        let target_device_bytes = vulkan_target
            .as_ref()
            .map_or(0, |t| t.device_alloc_bytes);
        let scale_factor = if !desc.scale_factor.is_finite() || desc.scale_factor <= 0.0 {
            1.0
        } else {
            desc.scale_factor
        };

        let pool = Arc::new(Mutex::new(SurfacePoolState {
            surface_id: desc.surface_id,
            extent: desc.initial_extent,
            scale_factor,
            resize_generation: 1,
            sequence_counter: 0,
            lease_counter: 0,
            max_buffers,
            slots,
            ready_queue: VecDeque::new(),
            active_leases: 0,
            coalesced_frames: 0,
            dropped_frames: 0,
            full_redraw_fallbacks: 0,
            open_fds: 0,
            host_bytes_allocated: 0,
            device_bytes_allocated: target_device_bytes,
            old_generation_bytes_retained: 0,
            live_lease_ids: Vec::new(),
            destroyed: false,
        }));

        accounting.active_surfaces.fetch_add(1, Ordering::Relaxed);

        Ok(Self {
            surface_id: desc.surface_id,
            extent: desc.initial_extent,
            scale_factor,
            resize_generation: 1,
            sequence_counter: 0,
            max_buffers,
            flags: desc.flags,
            use_opaque_fd: active_opaque_fd,
            require_opaque_fd,
            use_dmabuf: active_dmabuf,
            require_dmabuf,
            require_vulkan,
            strict_no_backend_fallback,
            strict_no_transport_fallback,
            pool,
            accounting,
            vulkan_pipeline,
            vulkan_target,
            opaque_fd_targets: [None, None, None],
            retired_opaque_targets: Vec::new(),
            dmabuf_targets: [None, None, None],
            retired_dmabuf_targets: Vec::new(),
            retired_pipelines: Vec::new(),
            resources,
            shared_route_policy: None,
            last_observed_policy: None,
            pending_producer_syncs: [None, None, None],
        })
    }

    pub fn attach_shared_route_policy(&mut self, policy: Arc<RwLock<AtRoutePolicy>>) {
        let current = *policy.read().unwrap_or_else(|e| e.into_inner());
        self.last_observed_policy = Some(current);
        self.shared_route_policy = Some(policy);
    }

    /// Synchronize surface transport/backend state when the parent renderer's route
    /// policy changes (for example, late consumer-import downgrade to memory frames).
    pub fn sync_route_policy(&mut self) {
        let Some(policy_lock) = self.shared_route_policy.as_ref() else {
            return;
        };
        let policy = *policy_lock.read().unwrap_or_else(|e| e.into_inner());
        if self.last_observed_policy == Some(policy) {
            return;
        }
        self.last_observed_policy = Some(policy);

        let forces_opengl = policy.mode == AtRouteMode::OpenGl as u32
            || policy.content_backend == AtContentBackend::OpenGl as u32;
        let disallows_gpu_transport = forces_opengl
            || policy.preferred_transport == AtTransportKind::Memory as u32
            || policy.gtk_renderer == AtGtkRendererKind::Cairo as u32;

        if disallows_gpu_transport {
            let allow_downgrade = policy.strict_no_transport_fallback == 0
                || policy.preferred_transport == AtTransportKind::Memory as u32
                || forces_opengl;
            if allow_downgrade {
                self.use_dmabuf = false;
                self.use_opaque_fd = false;
                if policy.strict_no_transport_fallback == 0 {
                    self.require_dmabuf = false;
                    self.require_opaque_fd = false;
                    self.strict_no_transport_fallback = false;
                }
                self.evict_non_memory_ready_slots();
            }
            if forces_opengl {
                self.retire_all_vulkan_resources();
            }
        } else if policy.preferred_transport == AtTransportKind::OpaqueFdGl as u32 {
            self.use_dmabuf = false;
            self.require_dmabuf = false;
            self.evict_non_memory_ready_slots();
        }
    }

    fn evict_non_memory_ready_slots(&mut self) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        let mut retained = VecDeque::new();
        let mut dropped = 0u32;
        let mut freed_fds = 0u32;
        while let Some(idx) = pool.ready_queue.pop_front() {
            let needs_evict = pool.slots.get(idx).is_some_and(|s| {
                s.state == AtSlotState::ProducerReady
                    && s.memory_data.is_none()
                    && ((s.rendered_via_dmabuf && !self.use_dmabuf)
                        || (s.rendered_via_opaque_fd && !self.use_opaque_fd))
            });
            if needs_evict {
                let s = &mut pool.slots[idx];
                s.damage_rects.clear();
                s.full_damage = false;
                s.rendered_via_dmabuf = false;
                s.rendered_via_opaque_fd = false;
                let _ = validate_slot_transition(s.state, AtSlotState::Free).map(|st| s.state = st);
                if self.pending_producer_syncs[idx].take().is_some() {
                    freed_fds = freed_fds.saturating_add(1);
                }
                dropped = dropped.saturating_add(1);
            } else {
                retained.push_back(idx);
            }
        }
        pool.ready_queue = retained;
        pool.dropped_frames = pool.dropped_frames.saturating_add(dropped);
        pool.open_fds = pool.open_fds.saturating_sub(freed_fds);
        if freed_fds > 0 {
            self.accounting.open_fds.fetch_sub(freed_fds, Ordering::Relaxed);
        }
    }

    fn retire_all_vulkan_resources(&mut self) {
        let Some(pipeline) = self.vulkan_pipeline.take() else {
            return;
        };
        let mut old_target_bytes = 0u64;
        if let Some(mut target) = self.vulkan_target.take() {
            old_target_bytes = target.device_alloc_bytes;
            pipeline.destroy_target(&mut target);
        }
        let mut released_device_bytes = 0u64;
        let mut freed_fds = 0u32;

        for idx in 0..self.opaque_fd_targets.len() {
            if let Some(mut slot_target) = self.opaque_fd_targets[idx].take() {
                let (is_leased, lease_id) = {
                    let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                    pool.slots
                        .get(idx)
                        .map_or((false, 0), |s| (SurfacePoolState::is_leased_state(s.state), s.lease_id))
                };
                if is_leased {
                    self.retired_opaque_targets.push((lease_id, slot_target));
                } else {
                    released_device_bytes = released_device_bytes.saturating_add(slot_target.allocation_size);
                    pipeline.destroy_opaque_fd_slot_target(&mut slot_target);
                }
            }
            if self.pending_producer_syncs[idx].take().is_some() {
                freed_fds = freed_fds.saturating_add(1);
            }
        }
        for idx in 0..self.dmabuf_targets.len() {
            if let Some(mut slot_target) = self.dmabuf_targets[idx].take() {
                let (is_leased, lease_id) = {
                    let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                    pool.slots
                        .get(idx)
                        .map_or((false, 0), |s| (SurfacePoolState::is_leased_state(s.state), s.lease_id))
                };
                if is_leased {
                    self.retired_dmabuf_targets.push((lease_id, slot_target));
                } else {
                    released_device_bytes = released_device_bytes.saturating_add(slot_target.allocation_size);
                    pipeline.destroy_dmabuf_slot_target(&mut slot_target);
                }
            }
        }
        {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            for slot in &mut pool.slots {
                if !SurfacePoolState::is_leased_state(slot.state) {
                    slot.device_bytes = 0;
                    if let Some(mut sync) = slot.pending_consumer_sync.take() {
                        if sync.sync_fd.take().is_some() {
                            freed_fds = freed_fds.saturating_add(1);
                        }
                    }
                }
            }
            pool.device_bytes_allocated = pool
                .device_bytes_allocated
                .saturating_sub(old_target_bytes)
                .saturating_sub(released_device_bytes);
            pool.open_fds = pool.open_fds.saturating_sub(freed_fds);
            if freed_fds > 0 {
                self.accounting.open_fds.fetch_sub(freed_fds, Ordering::Relaxed);
            }
        }
        if !self.retired_opaque_targets.is_empty() || !self.retired_dmabuf_targets.is_empty() {
            self.retired_pipelines.push(pipeline);
        }
        self.reclaim_retired_targets();
    }

    fn fallback_to_host_on_device_loss(&mut self) -> Result<(), AtResult> {
        if self.require_vulkan
            || self.strict_no_backend_fallback
            || self.require_dmabuf
            || self.require_opaque_fd
            || (self.strict_no_transport_fallback && (self.use_dmabuf || self.use_opaque_fd))
        {
            return Err(AtResult::DeviceLost);
        }
        self.use_dmabuf = false;
        self.use_opaque_fd = false;
        self.evict_non_memory_ready_slots();
        self.retire_all_vulkan_resources();
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        for slot in &mut pool.slots {
            if slot.state == AtSlotState::Quarantined {
                let _ = validate_slot_transition(slot.state, AtSlotState::Free).map(|st| slot.state = st);
            }
        }
        Ok(())
    }

    pub fn resize(&mut self, extent: &AtExtent) -> Result<(), AtResult> {
        let _size = frame_size(*extent)?;
        if self.extent == *extent {
            return Ok(());
        }
        self.reclaim_retired_targets();

        let next_generation = self.resize_generation + 1;
        let new_target = match &self.vulkan_pipeline {
            Some(pipeline) => Some(pipeline.create_target(extent.width, extent.height)?),
            None => None,
        };
        let new_target_device_bytes = new_target.as_ref().map_or(0, |t| t.device_alloc_bytes);

        let mut old_target_bytes = 0u64;
        if let (Some(pipeline), Some(mut target)) =
            (&self.vulkan_pipeline, self.vulkan_target.take())
        {
            old_target_bytes = target.device_alloc_bytes;
            pipeline.destroy_target(&mut target);
        }
        self.vulkan_target = new_target;

        for idx in 0..self.opaque_fd_targets.len() {
            if let Some(slot_target) = self.opaque_fd_targets[idx].take() {
                let (is_leased, lease_id) = {
                    let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                    pool.slots
                        .get(idx)
                        .map_or((false, 0), |s| (SurfacePoolState::is_leased_state(s.state), s.lease_id))
                };
                if is_leased {
                    self.retired_opaque_targets.push((lease_id, slot_target));
                } else if let Some(pipeline) = &self.vulkan_pipeline {
                    let mut t = slot_target;
                    pipeline.destroy_opaque_fd_slot_target(&mut t);
                }
            }
            if self.pending_producer_syncs[idx].take().is_some() {
                let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                pool.open_fds = pool.open_fds.saturating_sub(1);
                self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
            }
        }
        for idx in 0..self.dmabuf_targets.len() {
            if let Some(slot_target) = self.dmabuf_targets[idx].take() {
                let (is_leased, lease_id) = {
                    let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                    pool.slots
                        .get(idx)
                        .map_or((false, 0), |s| (SurfacePoolState::is_leased_state(s.state), s.lease_id))
                };
                if is_leased {
                    self.retired_dmabuf_targets.push((lease_id, slot_target));
                } else if let Some(pipeline) = &self.vulkan_pipeline {
                    let mut t = slot_target;
                    pipeline.destroy_dmabuf_slot_target(&mut t);
                }
            }
        }

        {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            let mut released_host_bytes = 0u64;
            let mut released_device_bytes = 0u64;
            let mut dropped = 0u32;
            let mut freed_fds = 0u32;
            let mut retained_delta = 0u64;

            for slot in &mut pool.slots {
                let leased = SurfacePoolState::is_leased_state(slot.state);
                if slot.state == AtSlotState::ProducerReady {
                    dropped = dropped.saturating_add(1);
                }
                released_device_bytes = released_device_bytes.saturating_add(slot.device_bytes);
                if leased {
                    // Lease owns its moved memory_data or retired opaque target until released.
                    retained_delta = retained_delta
                        .saturating_add(slot.host_bytes)
                        .saturating_add(slot.device_bytes);
                } else {
                    released_host_bytes = released_host_bytes.saturating_add(slot.host_bytes);
                }
                if let Some(mut sync) = slot.pending_consumer_sync.take() {
                    if sync.sync_fd.take().is_some() {
                        freed_fds = freed_fds.saturating_add(1);
                    }
                }
                slot.key = AllocationKey {
                    surface_id: self.surface_id,
                    slot_index: slot.key.slot_index,
                    resize_generation: next_generation,
                };
                slot.state = AtSlotState::Free;
                slot.allocated = false;
                slot.width = extent.width;
                slot.height = extent.height;
                slot.sequence = 0;
                slot.lease_id = 0;
                slot.memory_data = None;
                slot.damage_rects.clear();
                slot.full_damage = false;
                slot.host_bytes = 0;
                slot.device_bytes = 0;
            }

            pool.ready_queue.clear();
            pool.dropped_frames = pool.dropped_frames.saturating_add(dropped);
            pool.extent = *extent;
            pool.resize_generation = next_generation;
            pool.host_bytes_allocated = pool
                .host_bytes_allocated
                .saturating_sub(released_host_bytes);
            pool.device_bytes_allocated = pool
                .device_bytes_allocated
                .saturating_sub(old_target_bytes)
                .saturating_sub(released_device_bytes)
                .saturating_add(new_target_device_bytes);
            pool.old_generation_bytes_retained = pool
                .old_generation_bytes_retained
                .saturating_add(retained_delta);
            pool.open_fds = pool.open_fds.saturating_sub(freed_fds);

            if released_host_bytes > 0 {
                self.accounting
                    .host_bytes_allocated
                    .fetch_sub(released_host_bytes, Ordering::Relaxed);
            }
            if freed_fds > 0 {
                self.accounting
                    .open_fds
                    .fetch_sub(freed_fds, Ordering::Relaxed);
            }
        }

        self.extent = *extent;
        self.resize_generation = next_generation;
        Ok(())
    }

    fn reclaim_retired_targets(&mut self) {
        let live_leases = {
            let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            pool.live_lease_ids.clone()
        };
        let pipeline_ref = self.vulkan_pipeline.as_ref().or_else(|| self.retired_pipelines.first());
        if let Some(pipeline) = pipeline_ref {
            let mut idx = 0;
            while idx < self.retired_opaque_targets.len() {
                let (lease_id, _) = &self.retired_opaque_targets[idx];
                if !live_leases.contains(lease_id) {
                    let (_, mut target) = self.retired_opaque_targets.swap_remove(idx);
                    pipeline.destroy_opaque_fd_slot_target(&mut target);
                } else {
                    idx += 1;
                }
            }
            let mut idx = 0;
            while idx < self.retired_dmabuf_targets.len() {
                let (lease_id, _) = &self.retired_dmabuf_targets[idx];
                if !live_leases.contains(lease_id) {
                    let (_, mut target) = self.retired_dmabuf_targets.swap_remove(idx);
                    pipeline.destroy_dmabuf_slot_target(&mut target);
                } else {
                    idx += 1;
                }
            }
        }
        if self.retired_opaque_targets.is_empty() && self.retired_dmabuf_targets.is_empty() {
            self.retired_pipelines.clear();
        }
    }

    pub fn submit(&mut self, batch: &AtDrawBatch) -> Result<(), AtResult> {
        self.sync_route_policy();
        self.reclaim_retired_targets();

        if (batch.bg_rect_count > 0 && batch.bg_rects.is_null())
            || (batch.text_run_count > 0 && batch.text_runs.is_null())
            || (batch.image_run_count > 0 && batch.image_runs.is_null())
            || (batch.damage_count > 0 && batch.damage_rects.is_null())
            || (batch.bg_rect_count as usize
                > MAX_DAMAGE_BYTES / std::mem::size_of::<AtBgRect>())
            || (batch.text_run_count as usize
                > MAX_DAMAGE_BYTES / std::mem::size_of::<AtTextRun>())
            || (batch.image_run_count as usize
                > MAX_DAMAGE_BYTES / std::mem::size_of::<AtImageRun>())
            || (batch.damage_count as usize > MAX_DAMAGE_BYTES / std::mem::size_of::<AtRect>())
        {
            return Err(AtResult::InvalidArgument);
        }

        if self
            .vulkan_pipeline
            .as_ref()
            .is_some_and(|pipeline| pipeline.context.is_accelerated_halted())
        {
            self.fallback_to_host_on_device_loss()?;
        }

        let mailbox_coalesce = (self.flags & AT_SURFACE_FLAG_MAILBOX_COALESCE) != 0;
        let (slot, recycled_from_ready) = {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            let preferred = pool
                .slots
                .iter()
                .position(|s| {
                    s.allocated
                        && matches!(s.state, AtSlotState::Free | AtSlotState::VkReacquired)
                })
                .or_else(|| {
                    pool.slots
                        .iter()
                        .position(|s| matches!(s.state, AtSlotState::Free | AtSlotState::VkReacquired))
                });
            match preferred {
                Some(idx) => {
                    pool.slots[idx].state =
                        validate_slot_transition(pool.slots[idx].state, AtSlotState::VkRecording)?;
                    (idx, false)
                }
                None if mailbox_coalesce => {
                    if let Some(ready_idx) = pool.ready_queue.pop_front() {
                        pool.slots[ready_idx].state = validate_slot_transition(
                            pool.slots[ready_idx].state,
                            AtSlotState::Free,
                        )?;
                        pool.slots[ready_idx].state = validate_slot_transition(
                            pool.slots[ready_idx].state,
                            AtSlotState::VkRecording,
                        )?;
                        (ready_idx, true)
                    } else {
                        return Err(AtResult::NotReady);
                    }
                }
                None => return Err(AtResult::NotReady),
            }
        };

        let submit_res = self.submit_into_slot(slot, recycled_from_ready, mailbox_coalesce, batch);
        if submit_res.is_err() {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = pool.slots.get_mut(slot) {
                if s.state == AtSlotState::VkRecording || s.state == AtSlotState::VkSubmitted {
                    let target_state = if submit_res == Err(AtResult::DeviceLost) {
                        AtSlotState::Quarantined
                    } else {
                        AtSlotState::Free
                    };
                    let _ = validate_slot_transition(s.state, target_state).map(|st| s.state = st);
                }
                if recycled_from_ready && s.state == AtSlotState::Free {
                    // Nothing left to queue on failure.
                }
            }
        }
        submit_res
    }

    fn submit_into_slot(
        &mut self,
        slot: usize,
        recycled_from_ready: bool,
        mailbox_coalesce: bool,
        batch: &AtDrawBatch,
    ) -> Result<(), AtResult> {
        let bg_rects = if batch.bg_rect_count > 0 {
            unsafe { std::slice::from_raw_parts(batch.bg_rects, batch.bg_rect_count as usize) }
        } else {
            &[]
        };
        let text_runs = if batch.text_run_count > 0 {
            unsafe { std::slice::from_raw_parts(batch.text_runs, batch.text_run_count as usize) }
        } else {
            &[]
        };
        let image_runs = if batch.image_run_count > 0 {
            unsafe { std::slice::from_raw_parts(batch.image_runs, batch.image_run_count as usize) }
        } else {
            &[]
        };
        let damage_rects = if batch.damage_count > 0 {
            unsafe { std::slice::from_raw_parts(batch.damage_rects, batch.damage_count as usize) }
        } else {
            &[]
        };

        let frame_bytes = frame_size(self.extent)?;
        let full_background = bg_rects.iter().position(|bg| {
            bg.rect.x == 0
                && bg.rect.y == 0
                && bg.rect.width == self.extent.width
                && bg.rect.height == self.extent.height
        });
        let clear_color = full_background.map_or(0, |index| bg_rects[index].color_rgba);
        let clip = effective_clip(self.extent, batch.clip_rect);
        let resources_arc = Arc::clone(&self.resources);
        let resources = resources_arc.read().unwrap_or_else(|e| e.into_inner());
        let mut gpu_glyphs = Vec::new();
        let mut gpu_images = Vec::new();
        let mut gpu_eligible = bg_rects
            .len()
            .saturating_sub(usize::from(full_background.is_some()))
            <= MAX_GPU_BG_RECTS
            && bg_rects.iter().enumerate().all(|(index, bg)| {
                let a = bg.color_rgba.to_ne_bytes()[3];
                Some(index) == full_background
                    || a == 0
                    || a == 255
                    || (bg.rect.width > 0
                        && bg.rect.height > 0
                        && bg.rect.width <= 4096
                        && bg.rect.height <= 4096
                        && self.extent.width <= 4096
                        && self.extent.height <= 4096
                        && i64::from(self.extent.width) - i64::from(bg.rect.x)
                            <= i64::from(i32::MAX)
                        && i64::from(self.extent.height) - i64::from(bg.rect.y)
                            <= i64::from(i32::MAX))
            })
            && image_runs.len() <= MAX_GPU_IMAGES
            && (!text_runs.is_empty() || !bg_rects.is_empty() || !image_runs.is_empty())
            && text_runs.len() <= MAX_GPU_MASKS_PER_FRAME
            && clip.x0 < clip.x1
            && clip.y0 < clip.y1
            && self.vulkan_pipeline.is_some()
            && self.vulkan_target.is_some();

        if gpu_eligible {
            gpu_eligible = gpu_glyphs.try_reserve_exact(text_runs.len()).is_ok();
            let max_storage_bytes = self
                .vulkan_pipeline
                .as_ref()
                .unwrap()
                .max_storage_buffer_range() as usize;
            let mut bytes = 0usize;
            if gpu_eligible {
                for run in text_runs {
                    let Some(glyph) = resources.glyphs.get(&(run.font_id, run.glyph_index)) else {
                        gpu_eligible = false;
                        break;
                    };
                    let count = (glyph.width as usize).checked_mul(glyph.height as usize);
                    let padded = count.and_then(|count| count.checked_add(3)).map(|n| n & !3);
                    let total = padded.and_then(|n| bytes.checked_add(n));
                    if glyph.format != AtGlyphFormat::MonochromeMask
                        || count != Some(glyph.data.len())
                        || glyph.data.is_empty()
                        || glyph.width > i32::MAX as u32
                        || glyph.height > i32::MAX as u32
                        || total.is_none_or(|n| n > MAX_GPU_MASK_BYTES)
                        || padded.is_none_or(|n| n > max_storage_bytes)
                        || i64::from(self.extent.width) - i64::from(run.x) > i64::from(i32::MAX)
                        || i64::from(self.extent.height) - i64::from(run.y) > i64::from(i32::MAX)
                    {
                        gpu_eligible = false;
                        break;
                    }
                    bytes = total.unwrap();
                    gpu_glyphs.push((run, glyph));
                }
            }
            if gpu_eligible && gpu_images.try_reserve_exact(image_runs.len()).is_err() {
                gpu_eligible = false;
            }
            if gpu_eligible {
                let target = self.vulkan_target.as_ref().unwrap();
                for run in image_runs {
                    let Some(image) = resources.images.get(&run.image_id) else {
                        gpu_eligible = false;
                        break;
                    };
                    if !image_gpu_eligible(run, image, target, max_storage_bytes) {
                        gpu_eligible = false;
                        break;
                    }
                    let Some(total) = bytes.checked_add(image.data.len()) else {
                        gpu_eligible = false;
                        break;
                    };
                    if total > MAX_GPU_MASK_BYTES {
                        gpu_eligible = false;
                        break;
                    }
                    bytes = total;
                    gpu_images.push((run, image));
                }
            }
        }

        // DMA-BUF GPU zero-readback path when active & GPU-eligible.
        let mut dmabuf_device_bytes = 0u64;
        let mut rendered_via_dmabuf = false;
        let mut dmabuf_device_lost = false;

        if self.use_dmabuf && gpu_eligible {
            if let Some(pipeline) = &self.vulkan_pipeline {
                if self.dmabuf_targets[slot].is_none() {
                    if let Ok(slot_target) =
                        pipeline.create_dmabuf_slot_target(self.extent.width, self.extent.height)
                    {
                        dmabuf_device_bytes = slot_target.allocation_size;
                        self.dmabuf_targets[slot] = Some(slot_target);
                    }
                }
                if let Some(slot_target) = self.dmabuf_targets[slot].as_mut() {
                    if let Some(pending) =
                        take_slot_pending_consumer_sync(&self.pool, &self.accounting, slot)
                    {
                        slot_target.pending_consumer_sync = Some(pending);
                    }
                    let clip_rect = AtRect {
                        x: clip.x0 as i32,
                        y: clip.y0 as i32,
                        width: (clip.x1 - clip.x0) as u32,
                        height: (clip.y1 - clip.y0) as u32,
                    };
                    match pipeline.render_to_dmabuf_slot(
                        slot_target,
                        clear_color,
                        bg_rects,
                        full_background,
                        &gpu_glyphs,
                        &gpu_images,
                        clip_rect,
                    ) {
                        Ok(()) => rendered_via_dmabuf = true,
                        Err(err) if self.require_dmabuf || self.strict_no_transport_fallback => {
                            return Err(err);
                        }
                        Err(AtResult::DeviceLost) => {
                            dmabuf_device_lost = true;
                        }
                        Err(_) => {}
                    }
                } else if self.require_dmabuf || self.strict_no_transport_fallback {
                    return Err(AtResult::Unsupported);
                }
            }
        } else if self.use_dmabuf && (self.require_dmabuf || self.strict_no_transport_fallback) {
            return Err(AtResult::Unsupported);
        }
        if dmabuf_device_lost {
            self.fallback_to_host_on_device_loss()?;
            dmabuf_device_bytes = 0;
        }

        // Opaque-FD GPU zero-readback path when active & GPU-eligible
        let mut exported_prod_sync: Option<OwnedFd> = None;
        let mut opaque_device_bytes = 0u64;
        let mut rendered_via_opaque_fd = false;
        let mut opaque_device_lost = false;

        if self.use_opaque_fd && !rendered_via_dmabuf && gpu_eligible {
            if let Some(pipeline) = &self.vulkan_pipeline {
                if self.opaque_fd_targets[slot].is_none() {
                    if let Ok(slot_target) =
                        pipeline.create_opaque_fd_slot_target(self.extent.width, self.extent.height)
                    {
                        opaque_device_bytes = slot_target.allocation_size;
                        self.opaque_fd_targets[slot] = Some(slot_target);
                    }
                }
                if let Some(slot_target) = self.opaque_fd_targets[slot].as_mut() {
                    if let Some(pending) =
                        take_slot_pending_consumer_sync(&self.pool, &self.accounting, slot)
                    {
                        slot_target.pending_consumer_sync = Some(pending);
                    }
                    let clip_rect = AtRect {
                        x: clip.x0 as i32,
                        y: clip.y0 as i32,
                        width: (clip.x1 - clip.x0) as u32,
                        height: (clip.y1 - clip.y0) as u32,
                    };
                    match pipeline.render_to_opaque_fd_slot(
                        slot_target,
                        clear_color,
                        bg_rects,
                        full_background,
                        &gpu_glyphs,
                        &gpu_images,
                        clip_rect,
                    ) {
                        Ok(prod_sync) => {
                            exported_prod_sync = prod_sync;
                            rendered_via_opaque_fd = true;
                        }
                        Err(err) if self.require_opaque_fd || self.strict_no_transport_fallback => {
                            return Err(err);
                        }
                        Err(AtResult::DeviceLost) => {
                            opaque_device_lost = true;
                        }
                        Err(_) => {}
                    }
                } else if self.require_opaque_fd || self.strict_no_transport_fallback {
                    return Err(AtResult::Unsupported);
                }
            }
        } else if self.use_opaque_fd
            && !rendered_via_dmabuf
            && (self.require_opaque_fd || self.strict_no_transport_fallback)
        {
            return Err(AtResult::Unsupported);
        }
        if opaque_device_lost {
            self.fallback_to_host_on_device_loss()?;
            opaque_device_bytes = 0;
        }

        let mut pixels_opt: Option<Vec<u8>> = None;
        if !rendered_via_dmabuf && !rendered_via_opaque_fd {
            if self.require_opaque_fd
                || self.require_dmabuf
                || (self.strict_no_transport_fallback && (self.use_dmabuf || self.use_opaque_fd))
            {
                return Err(AtResult::Unsupported);
            }

            let gpu_pixels = match (&self.vulkan_pipeline, &self.vulkan_target) {
                (Some(pipeline), Some(target)) if gpu_eligible => Some(pipeline.render_layers_clipped(
                    target,
                    clear_color,
                    bg_rects,
                    full_background,
                    &gpu_glyphs,
                    &gpu_images,
                    AtRect {
                        x: clip.x0 as i32,
                        y: clip.y0 as i32,
                        width: (clip.x1 - clip.x0) as u32,
                        height: (clip.y1 - clip.y0) as u32,
                    },
                )),
                (Some(pipeline), Some(target)) => Some(pipeline.render_clear(target, clear_color)),
                _ => None,
            };

            let mut cpu_composition = !gpu_eligible;
            let mut pixels = match gpu_pixels {
                Some(Ok(pixels)) => pixels,
                Some(Err(AtResult::DeviceLost)) => {
                    self.fallback_to_host_on_device_loss()?;
                    cpu_composition = true;
                    let existing = {
                        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                        pool.slots[slot].memory_data.take()
                    };
                    let mut fallback = match existing {
                        Some(mut buf) if buf.len() == frame_bytes => {
                            buf.fill(0);
                            buf
                        }
                        _ => zeroed_frame(frame_bytes)?,
                    };
                    if full_background.is_some() && clear_color != 0 {
                        let bytes = clear_color.to_ne_bytes();
                        for px in fallback.chunks_exact_mut(4) {
                            px.copy_from_slice(&bytes);
                        }
                    }
                    fallback
                }
                Some(Err(AtResult::OutOfMemory)) | None => {
                    cpu_composition = true;
                    // Reuse slot buffer lazily if already allocated, else allocate on demand
                    let existing = {
                        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
                        pool.slots[slot].memory_data.take()
                    };
                    let mut fallback = match existing {
                        Some(mut buf) if buf.len() == frame_bytes => {
                            buf.fill(0);
                            buf
                        }
                        _ => zeroed_frame(frame_bytes)?,
                    };
                    if full_background.is_some() && clear_color != 0 {
                        let bytes = clear_color.to_ne_bytes();
                        for px in fallback.chunks_exact_mut(4) {
                            px.copy_from_slice(&bytes);
                        }
                    }
                    fallback
                }
                Some(Err(error)) => return Err(error),
            };
            if pixels.len() != frame_bytes {
                return Err(AtResult::DeviceLost);
            }

            if cpu_composition {
                for run in image_runs.iter().filter(|r| r.layer == 0) {
                    draw_image_run(&mut pixels, self.extent.width, clip, &resources, run);
                }
                for (index, bg) in bg_rects.iter().enumerate() {
                    if Some(index) == full_background {
                        continue;
                    }
                    draw_bg_rect(&mut pixels, self.extent.width, clip, bg);
                }
                for run in image_runs.iter().filter(|r| r.layer == 1) {
                    draw_image_run(&mut pixels, self.extent.width, clip, &resources, run);
                }
                for run in text_runs {
                    draw_text_run(&mut pixels, self.extent.width, clip, &resources, run);
                }
                for run in image_runs.iter().filter(|r| r.layer >= 2) {
                    draw_image_run(&mut pixels, self.extent.width, clip, &resources, run);
                }
            }
            pixels_opt = Some(pixels);
        }

        if let Some(prev_fd) = self.pending_producer_syncs[slot].take() {
            drop(prev_fd);
            self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            pool.open_fds = pool.open_fds.saturating_sub(1);
        }
        if let Some(prod_fd) = exported_prod_sync {
            self.pending_producer_syncs[slot] = Some(prod_fd);
            self.accounting.open_fds.fetch_add(1, Ordering::Relaxed);
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            pool.open_fds = pool.open_fds.saturating_add(1);
        }

        self.sequence_counter += 1;
        let seq = if batch.sequence > 0 {
            batch.sequence
        } else {
            self.sequence_counter
        };

        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.sequence_counter = self.sequence_counter;

        let mut dropped_damage = Vec::new();
        let mut had_dropped = false;
        let mut had_full_dropped = false;
        if recycled_from_ready {
            had_dropped = true;
            pool.coalesced_frames = pool.coalesced_frames.saturating_add(1);
            pool.dropped_frames = pool.dropped_frames.saturating_add(1);
            if pool.slots[slot].full_damage {
                had_full_dropped = true;
            } else {
                dropped_damage.extend_from_slice(&pool.slots[slot].damage_rects);
            }
        }
        if mailbox_coalesce {
            while let Some(old_idx) = pool.ready_queue.pop_front() {
                had_dropped = true;
                pool.coalesced_frames = pool.coalesced_frames.saturating_add(1);
                pool.dropped_frames = pool.dropped_frames.saturating_add(1);
                if pool.slots[old_idx].full_damage {
                    had_full_dropped = true;
                } else {
                    dropped_damage.extend_from_slice(&pool.slots[old_idx].damage_rects);
                }
                pool.slots[old_idx].damage_rects.clear();
                pool.slots[old_idx].full_damage = false;
                pool.slots[old_idx].rendered_via_opaque_fd = false;
                pool.slots[old_idx].rendered_via_dmabuf = false;
                if self.pending_producer_syncs[old_idx].take().is_some() {
                    pool.open_fds = pool.open_fds.saturating_sub(1);
                    self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
                }
                pool.slots[old_idx].state =
                    validate_slot_transition(pool.slots[old_idx].state, AtSlotState::Free)?;
            }
        }

        let current_is_full = damage_rects.is_empty();
        let mut next_damage_rects = Vec::new();
        let mut next_is_full = false;
        if current_is_full
            || had_full_dropped
            || dropped_damage.len().saturating_add(damage_rects.len()) > MAX_CARRIED_DAMAGE_RECTS
        {
            next_is_full = true;
            next_damage_rects
                .try_reserve_exact(1)
                .map_err(|_| AtResult::OutOfMemory)?;
            next_damage_rects.push(AtRect {
                x: 0,
                y: 0,
                width: self.extent.width,
                height: self.extent.height,
            });
            if had_dropped && !current_is_full {
                pool.full_redraw_fallbacks = pool.full_redraw_fallbacks.saturating_add(1);
            }
        } else {
            let total_rects = dropped_damage.len() + damage_rects.len();
            next_damage_rects
                .try_reserve_exact(total_rects.max(1))
                .map_err(|_| AtResult::OutOfMemory)?;
            next_damage_rects.extend_from_slice(&dropped_damage);
            for &r in damage_rects {
                if !next_damage_rects.contains(&r) {
                    next_damage_rects.push(r);
                }
            }
        }

        pool.ready_queue
            .try_reserve(1)
            .map_err(|_| AtResult::OutOfMemory)?;

        let new_host_bytes = pixels_opt.as_ref().map_or(0, |p| p.len() as u64);
        let old_host_bytes = pool.slots[slot].host_bytes;
        if new_host_bytes != old_host_bytes {
            pool.host_bytes_allocated = pool
                .host_bytes_allocated
                .saturating_sub(old_host_bytes)
                .saturating_add(new_host_bytes);
            if new_host_bytes > old_host_bytes {
                self.accounting
                    .host_bytes_allocated
                    .fetch_add(new_host_bytes - old_host_bytes, Ordering::Relaxed);
            } else {
                self.accounting
                    .host_bytes_allocated
                    .fetch_sub(old_host_bytes - new_host_bytes, Ordering::Relaxed);
            }
        }
        let total_device_bytes = opaque_device_bytes.saturating_add(dmabuf_device_bytes);
        if total_device_bytes > 0 {
            pool.slots[slot].device_bytes = pool.slots[slot]
                .device_bytes
                .saturating_add(total_device_bytes);
            pool.device_bytes_allocated = pool
                .device_bytes_allocated
                .saturating_add(total_device_bytes);
        }

        let s = &mut pool.slots[slot];
        if !s.allocated {
            s.allocated = true;
            s.allocation_generation = s.allocation_generation.saturating_add(1);
        }
        s.key = AllocationKey {
            surface_id: self.surface_id,
            slot_index: slot as u32,
            resize_generation: self.resize_generation,
        };
        s.width = self.extent.width;
        s.height = self.extent.height;
        s.memory_data = pixels_opt;
        s.rendered_via_opaque_fd = rendered_via_opaque_fd;
        s.rendered_via_dmabuf = rendered_via_dmabuf;
        s.sequence = seq;
        s.damage_rects = next_damage_rects;
        s.full_damage = next_is_full;
        s.host_bytes = new_host_bytes;
        s.state = validate_slot_transition(s.state, AtSlotState::VkSubmitted)?;
        s.state = validate_slot_transition(s.state, AtSlotState::ProducerReady)?;
        pool.ready_queue.push_back(slot);
        Ok(())
    }

    pub fn poll_frame(&mut self) -> Result<FrameLease, AtResult> {
        if self.use_opaque_fd && self.strict_no_transport_fallback {
            return Err(AtResult::Unsupported);
        }
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        let slot_idx = *pool.ready_queue.front().ok_or(AtResult::NotReady)?;
        if pool.slots[slot_idx].memory_data.is_none() {
            return Err(AtResult::Unsupported);
        }
        pool.lease_counter = pool.lease_counter.saturating_add(1);
        let lease_id = pool.lease_counter;
        let scale_factor = pool.scale_factor;
        let slot = &mut pool.slots[slot_idx];
        slot.state = validate_slot_transition(slot.state, AtSlotState::GdkLeased)?;
        slot.lease_id = lease_id;

        let memory_pixels = slot.memory_data.take().unwrap();
        let damage_rects = std::mem::take(&mut slot.damage_rects);
        let key = slot.key;
        let allocation_generation = slot.allocation_generation;
        let sequence = slot.sequence;
        let extent = AtExtent {
            width: slot.width,
            height: slot.height,
        };
        let memory_stride = slot.width * 4;
        let retained_bytes = memory_pixels.len() as u64;

        pool.ready_queue.pop_front();
        pool.active_leases = pool.active_leases.saturating_add(1);
        pool.live_lease_ids.push(lease_id);

        Ok(FrameLease {
            surface_id: key.surface_id,
            sequence,
            resize_generation: key.resize_generation,
            allocation_generation,
            lease_id,
            slot_index: key.slot_index,
            extent,
            scale_factor,
            memory_pixels,
            memory_stride,
            damage_rects,
            retained_bytes,
            pool: Arc::clone(&self.pool),
            accounting: Arc::clone(&self.accounting),
        })
    }

    pub fn poll_opaque_fd_frame(&mut self) -> Result<OpaqueFdFrameLease, AtResult> {
        if !self.use_opaque_fd {
            return Err(AtResult::Unsupported);
        }
        let pipeline = self.vulkan_pipeline.as_ref().ok_or(AtResult::Unsupported)?;
        let slot_idx = {
            let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            let idx = *pool.ready_queue.front().ok_or(AtResult::NotReady)?;
            if !pool.slots[idx].rendered_via_opaque_fd {
                return Err(AtResult::Unsupported);
            }
            idx
        };
        let slot_target = self.opaque_fd_targets[slot_idx]
            .as_ref()
            .ok_or(AtResult::Unsupported)?;
        let memory_fd = pipeline.export_slot_memory_fd(slot_target)?;
        let consumer_sync_fd = if pipeline.context.has_bidirectional_binary_semaphore {
            Some(pipeline.export_semaphore_fd(
                slot_target.consumer_semaphore,
                vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD,
            )?)
        } else {
            None
        };
        let producer_sync_fd = self.pending_producer_syncs[slot_idx].take();

        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.lease_counter = pool.lease_counter.saturating_add(1);
        let lease_id = pool.lease_counter;
        let scale_factor = pool.scale_factor;
        let slot = &mut pool.slots[slot_idx];
        slot.state = validate_slot_transition(slot.state, AtSlotState::Exported)?;
        slot.lease_id = lease_id;
        slot.import_generation = slot.import_generation.saturating_add(1);

        let key = slot.key;
        let allocation_generation = slot.allocation_generation;
        let import_generation = slot.import_generation;
        let sequence = slot.sequence;
        let extent = AtExtent {
            width: slot.width,
            height: slot.height,
        };
        let damage_rects = std::mem::take(&mut slot.damage_rects);
        let retained_bytes = slot.device_bytes;

        pool.ready_queue.pop_front();
        pool.active_leases = pool.active_leases.saturating_add(1);
        pool.live_lease_ids.push(lease_id);

        let producer_sync_kind = if producer_sync_fd.is_some() {
            AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32
        } else {
            AtSyncHandleKind::None as u32
        };
        let consumer_sync_kind = if consumer_sync_fd.is_some() {
            AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32
        } else {
            AtSyncHandleKind::None as u32
        };
        // memory_fd (+1), producer_sync_fd (+0 net, transferred from pending), and
        // consumer_sync_fd (+1) are all owned by the lease until release.
        let new_fd_count = 1u32.saturating_add(u32::from(consumer_sync_fd.is_some()));
        let exported_fd_count = new_fd_count.saturating_add(u32::from(producer_sync_fd.is_some()));
        pool.open_fds = pool.open_fds.saturating_add(new_fd_count);
        self.accounting
            .open_fds
            .fetch_add(new_fd_count, Ordering::Relaxed);

        Ok(OpaqueFdFrameLease {
            surface_id: key.surface_id,
            sequence,
            resize_generation: key.resize_generation,
            allocation_generation,
            import_generation,
            lease_id,
            slot_index: key.slot_index,
            extent,
            scale_factor,
            pixel_format: AtPixelFormat::Rgba8 as u32,
            vulkan_format: AT_VK_FORMAT_R8G8B8A8_UNORM,
            gl_internal_format: AT_GL_RGBA8,
            tiling: AtImageTiling::Optimal as u32,
            dedicated_allocation: u32::from(slot_target.dedicated_allocation),
            device_uuid: pipeline.context.device_uuid,
            allocation_size: slot_target.allocation_size,
            binding_offset: slot_target.binding_offset,
            memory_fd: Some(memory_fd),
            producer_sync_kind,
            producer_sync_fd,
            consumer_sync_kind,
            consumer_sync_fd,
            src_queue_family_index: pipeline.context.queue_family_index,
            dst_queue_family_index: AT_QUEUE_FAMILY_EXTERNAL,
            damage_rects,
            retained_bytes,
            pool: Arc::clone(&self.pool),
            accounting: Arc::clone(&self.accounting),
            exported_fd_count,
        })
    }

    pub fn poll_dmabuf_frame(&mut self) -> Result<DmabufFrameLease, AtResult> {
        if !self.use_dmabuf {
            return Err(AtResult::Unsupported);
        }
        let pipeline = self.vulkan_pipeline.as_ref().ok_or(AtResult::Unsupported)?;
        let slot_idx = {
            let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            let idx = *pool.ready_queue.front().ok_or(AtResult::NotReady)?;
            if !pool.slots[idx].rendered_via_dmabuf {
                return Err(AtResult::Unsupported);
            }
            idx
        };
        let slot_target = self.dmabuf_targets[slot_idx]
            .as_ref()
            .ok_or(AtResult::Unsupported)?;
        let plane_fd = pipeline.export_dmabuf_memory_fd(slot_target)?;
        let num_planes = slot_target.plane_count;
        let fourcc = slot_target.fourcc;
        let modifier = slot_target.drm_format_modifier;
        let plane_offsets = slot_target.plane_offsets;
        let plane_strides = slot_target.plane_strides;
        let pixel_format = slot_target.pixel_format as u32;

        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.lease_counter = pool.lease_counter.saturating_add(1);
        let lease_id = pool.lease_counter;
        let scale_factor = pool.scale_factor;
        let slot = &mut pool.slots[slot_idx];
        slot.state = validate_slot_transition(slot.state, AtSlotState::Exported)?;
        slot.lease_id = lease_id;
        slot.import_generation = slot.import_generation.saturating_add(1);

        let key = slot.key;
        let allocation_generation = slot.allocation_generation;
        let import_generation = slot.import_generation;
        let sequence = slot.sequence;
        let extent = AtExtent {
            width: slot.width,
            height: slot.height,
        };
        let damage_rects = std::mem::take(&mut slot.damage_rects);
        let retained_bytes = slot.device_bytes;

        pool.ready_queue.pop_front();
        pool.active_leases = pool.active_leases.saturating_add(1);
        pool.live_lease_ids.push(lease_id);
        let exported_fd_count = num_planes;
        pool.open_fds = pool.open_fds.saturating_add(exported_fd_count);
        self.accounting
            .open_fds
            .fetch_add(exported_fd_count, Ordering::Relaxed);

        let mut plane_fds: [Option<OwnedFd>; 4] = [None, None, None, None];
        plane_fds[0] = Some(plane_fd);

        Ok(DmabufFrameLease {
            surface_id: key.surface_id,
            sequence,
            resize_generation: key.resize_generation,
            allocation_generation,
            import_generation,
            lease_id,
            slot_index: key.slot_index,
            extent,
            scale_factor,
            pixel_format,
            fourcc,
            modifier,
            num_planes,
            plane_fds,
            plane_offsets,
            plane_strides,
            damage_rects,
            retained_bytes,
            pool: Arc::clone(&self.pool),
            accounting: Arc::clone(&self.accounting),
            exported_fd_count,
        })
    }

    pub fn notify_consumer_done(
        &mut self,
        completion: &AtConsumerCompletion,
    ) -> Result<(), AtResult> {
        validate_consumer_completion(completion)?;
        let dup_sync = if completion.sync_fd >= 0 {
            Some(dup_fd_cloexec(completion.sync_fd)?)
        } else {
            None
        };
        let sync_kind = match completion.sync_kind {
            x if x == AtSyncHandleKind::None as u32 => AtSyncHandleKind::None,
            x if x == AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32 => {
                AtSyncHandleKind::OpaqueBinarySemaphoreFd
            }
            x if x == AtSyncHandleKind::SyncFileFd as u32 => AtSyncHandleKind::SyncFileFd,
            _ => return Err(AtResult::InvalidArgument),
        };

        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        let Some(slot) = pool.slot_mut_matching(
            completion.surface_id,
            completion.slot_index,
            completion.resize_generation,
            completion.allocation_generation,
            completion.lease_id,
        ) else {
            return Err(AtResult::InvalidArgument);
        };
        if slot.sequence != completion.sequence || !SurfacePoolState::is_leased_state(slot.state) {
            return Err(AtResult::InvalidArgument);
        }
        slot.state = validate_slot_transition(slot.state, AtSlotState::ConsumerRetiring)?;
        let had_prev_fd = slot
            .pending_consumer_sync
            .as_ref()
            .is_some_and(|p| p.sync_fd.is_some());
        let has_new_fd = dup_sync.is_some();
        slot.pending_consumer_sync = Some(PendingConsumerSync {
            sync_kind,
            sync_fd: dup_sync,
            cancelled: completion.cancelled != 0,
        });
        if has_new_fd && !had_prev_fd {
            pool.open_fds = pool.open_fds.saturating_add(1);
            self.accounting.open_fds.fetch_add(1, Ordering::Relaxed);
        } else if !has_new_fd && had_prev_fd {
            pool.open_fds = pool.open_fds.saturating_sub(1);
            self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn stats(&self) -> AtSurfaceStats {
        let vk_stats = self
            .vulkan_pipeline
            .as_ref()
            .map(|p| p.context.stats_snapshot())
            .unwrap_or_default();
        let pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        let mut slot_states = [0u32; 4];
        let mut allocated_slots = 0u32;
        let mut quarantined_slots = 0u32;
        for (idx, s) in pool.slots.iter().enumerate() {
            if idx < slot_states.len() {
                slot_states[idx] = s.state as u32;
            }
            if s.allocated {
                allocated_slots = allocated_slots.saturating_add(1);
            }
            if s.state == AtSlotState::Quarantined {
                quarantined_slots = quarantined_slots.saturating_add(1);
            }
        }
        AtSurfaceStats {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceStats>() as u32,
            surface_id: pool.surface_id,
            resize_generation: pool.resize_generation,
            sequence_counter: pool.sequence_counter,
            allocated_slots,
            active_leases: pool.active_leases,
            pending_ready_frames: pool.ready_queue.len() as u32,
            coalesced_frames: pool.coalesced_frames,
            dropped_frames: pool.dropped_frames,
            quarantined_slots,
            slot_states,
            open_fds: pool.open_fds,
            full_redraw_fallbacks: pool.full_redraw_fallbacks,
            host_bytes_allocated: pool.host_bytes_allocated,
            device_bytes_allocated: pool.device_bytes_allocated,
            old_generation_bytes_retained: pool.old_generation_bytes_retained,
            diagnostic_readback_bytes: vk_stats.diagnostic_readback_bytes,
            gpu_copy_bytes: vk_stats.gpu_copy_bytes,
        }
    }
}

pub struct FrameLease {
    pub surface_id: u64,
    pub sequence: u64,
    pub resize_generation: u64,
    pub allocation_generation: u64,
    pub lease_id: u64,
    pub slot_index: u32,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub memory_pixels: Vec<u8>,
    pub memory_stride: u32,
    pub damage_rects: Vec<AtRect>,
    retained_bytes: u64,
    pool: Arc<Mutex<SurfacePoolState>>,
    accounting: Arc<RendererAccounting>,
}

pub struct OpaqueFdFrameLease {
    pub surface_id: u64,
    pub sequence: u64,
    pub resize_generation: u64,
    pub allocation_generation: u64,
    pub import_generation: u64,
    pub lease_id: u64,
    pub slot_index: u32,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub pixel_format: u32,
    pub vulkan_format: u32,
    pub gl_internal_format: u32,
    pub tiling: u32,
    pub dedicated_allocation: u32,
    pub device_uuid: [u8; 16],
    pub allocation_size: u64,
    pub binding_offset: u64,
    pub memory_fd: Option<OwnedFd>,
    pub producer_sync_kind: u32,
    pub producer_sync_fd: Option<OwnedFd>,
    pub consumer_sync_kind: u32,
    pub consumer_sync_fd: Option<OwnedFd>,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub damage_rects: Vec<AtRect>,
    retained_bytes: u64,
    pool: Arc<Mutex<SurfacePoolState>>,
    accounting: Arc<RendererAccounting>,
    exported_fd_count: u32,
}

impl OpaqueFdFrameLease {
    pub fn notify_consumer_done(&self, completion: &AtConsumerCompletion) -> Result<(), AtResult> {
        validate_consumer_completion(completion)?;
        if completion.surface_id != self.surface_id
            || completion.resize_generation != self.resize_generation
            || completion.allocation_generation != self.allocation_generation
            || completion.sequence != self.sequence
            || completion.lease_id != self.lease_id
            || completion.slot_index != self.slot_index
        {
            return Err(AtResult::InvalidArgument);
        }
        let dup_sync = if completion.sync_fd >= 0 {
            Some(dup_fd_cloexec(completion.sync_fd)?)
        } else {
            None
        };
        let sync_kind = match completion.sync_kind {
            x if x == AtSyncHandleKind::None as u32 => AtSyncHandleKind::None,
            x if x == AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32 => {
                AtSyncHandleKind::OpaqueBinarySemaphoreFd
            }
            x if x == AtSyncHandleKind::SyncFileFd as u32 => AtSyncHandleKind::SyncFileFd,
            _ => return Err(AtResult::InvalidArgument),
        };
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        if pool.destroyed {
            return Ok(());
        }
        let Some(slot) = pool.slot_mut_matching(
            self.surface_id,
            self.slot_index,
            self.resize_generation,
            self.allocation_generation,
            self.lease_id,
        ) else {
            return Ok(());
        };
        if SurfacePoolState::is_leased_state(slot.state) {
            slot.state = validate_slot_transition(slot.state, AtSlotState::ConsumerRetiring)?;
            let had_prev_fd = slot
                .pending_consumer_sync
                .as_ref()
                .is_some_and(|p| p.sync_fd.is_some());
            let has_new_fd = dup_sync.is_some();
            slot.pending_consumer_sync = Some(PendingConsumerSync {
                sync_kind,
                sync_fd: dup_sync,
                cancelled: completion.cancelled != 0,
            });
            if has_new_fd && !had_prev_fd {
                pool.open_fds = pool.open_fds.saturating_add(1);
                self.accounting.open_fds.fetch_add(1, Ordering::Relaxed);
            } else if !has_new_fd && had_prev_fd {
                pool.open_fds = pool.open_fds.saturating_sub(1);
                self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        for fd in self.pending_producer_syncs.iter_mut() {
            if fd.take().is_some() {
                self.accounting.open_fds.fetch_sub(1, Ordering::Relaxed);
            }
        }
        {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            pool.destroyed = true;
            let mut freed_host = 0u64;
            let mut freed_fds = 0u32;
            for slot in &mut pool.slots {
                if !SurfacePoolState::is_leased_state(slot.state) {
                    freed_host = freed_host.saturating_add(slot.host_bytes);
                }
                if let Some(mut sync) = slot.pending_consumer_sync.take() {
                    if sync.sync_fd.take().is_some() {
                        freed_fds = freed_fds.saturating_add(1);
                    }
                }
                slot.memory_data = None;
                slot.damage_rects.clear();
            }
            pool.ready_queue.clear();
            if freed_host > 0 {
                self.accounting
                    .host_bytes_allocated
                    .fetch_sub(freed_host, Ordering::Relaxed);
            }
            if freed_fds > 0 {
                self.accounting
                    .open_fds
                    .fetch_sub(freed_fds, Ordering::Relaxed);
            }
        }
        self.accounting.active_surfaces.fetch_sub(1, Ordering::Relaxed);
        if let Some(pipeline) = self
            .vulkan_pipeline
            .as_ref()
            .or_else(|| self.retired_pipelines.first())
        {
            for target in self.opaque_fd_targets.iter_mut().flatten() {
                pipeline.destroy_opaque_fd_slot_target(target);
            }
            for (_, mut target) in self.retired_opaque_targets.drain(..) {
                pipeline.destroy_opaque_fd_slot_target(&mut target);
            }
            for target in self.dmabuf_targets.iter_mut().flatten() {
                pipeline.destroy_dmabuf_slot_target(target);
            }
            for (_, mut target) in self.retired_dmabuf_targets.drain(..) {
                pipeline.destroy_dmabuf_slot_target(&mut target);
            }
            if let Some(mut target) = self.vulkan_target.take() {
                pipeline.destroy_target(&mut target);
            }
        }
        self.retired_pipelines.clear();
    }
}

impl Drop for FrameLease {
    fn drop(&mut self) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.active_leases = pool.active_leases.saturating_sub(1);
        pool.release_lease_id(self.lease_id);
        let returned_pixels = std::mem::take(&mut self.memory_pixels);
        if !pool.destroyed {
            if let Some(slot) = pool.slot_mut_matching(
                self.surface_id,
                self.slot_index,
                self.resize_generation,
                self.allocation_generation,
                self.lease_id,
            ) {
                slot.memory_data = Some(returned_pixels);
                slot.state = AtSlotState::Free;
                slot.lease_id = 0;
                return;
            }
        }
        pool.old_generation_bytes_retained = pool
            .old_generation_bytes_retained
            .saturating_sub(self.retained_bytes);
        if self.retained_bytes > 0 {
            self.accounting
                .host_bytes_allocated
                .fetch_sub(self.retained_bytes, Ordering::Relaxed);
        }
    }
}

impl Drop for OpaqueFdFrameLease {
    fn drop(&mut self) {
        self.memory_fd = None;
        self.producer_sync_fd = None;
        self.consumer_sync_fd = None;
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.active_leases = pool.active_leases.saturating_sub(1);
        pool.release_lease_id(self.lease_id);
        pool.open_fds = pool.open_fds.saturating_sub(self.exported_fd_count);
        if self.exported_fd_count > 0 {
            self.accounting
                .open_fds
                .fetch_sub(self.exported_fd_count, Ordering::Relaxed);
        }
        if !pool.destroyed {
            if let Some(slot) = pool.slot_mut_matching(
                self.surface_id,
                self.slot_index,
                self.resize_generation,
                self.allocation_generation,
                self.lease_id,
            ) {
                let next = if slot.pending_consumer_sync.is_some() {
                    AtSlotState::VkReacquired
                } else {
                    AtSlotState::Free
                };
                slot.state = next;
                slot.lease_id = 0;
                return;
            }
        }
        pool.old_generation_bytes_retained = pool
            .old_generation_bytes_retained
            .saturating_sub(self.retained_bytes);
    }
}

/// Exported DMA-BUF frame lease: carries per-plane FDs and layout metadata.
pub struct DmabufFrameLease {
    pub surface_id: u64,
    pub sequence: u64,
    pub resize_generation: u64,
    pub allocation_generation: u64,
    pub import_generation: u64,
    pub lease_id: u64,
    pub slot_index: u32,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub pixel_format: u32,
    pub fourcc: u32,
    pub modifier: u64,
    pub num_planes: u32,
    pub plane_fds: [Option<OwnedFd>; 4],
    pub plane_offsets: [u64; 4],
    pub plane_strides: [u64; 4],
    pub damage_rects: Vec<AtRect>,
    retained_bytes: u64,
    pool: Arc<Mutex<SurfacePoolState>>,
    accounting: Arc<RendererAccounting>,
    exported_fd_count: u32,
}

impl Drop for DmabufFrameLease {
    fn drop(&mut self) {
        for fd in self.plane_fds.iter_mut() {
            *fd = None;
        }
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        pool.active_leases = pool.active_leases.saturating_sub(1);
        pool.release_lease_id(self.lease_id);
        pool.open_fds = pool.open_fds.saturating_sub(self.exported_fd_count);
        if self.exported_fd_count > 0 {
            self.accounting
                .open_fds
                .fetch_sub(self.exported_fd_count, Ordering::Relaxed);
        }
        if !pool.destroyed {
            if let Some(slot) = pool.slot_mut_matching(
                self.surface_id,
                self.slot_index,
                self.resize_generation,
                self.allocation_generation,
                self.lease_id,
            ) {
                let next = if slot.pending_consumer_sync.is_some() {
                    AtSlotState::VkReacquired
                } else {
                    AtSlotState::Free
                };
                slot.state = next;
                slot.lease_id = 0;
                return;
            }
        }
        pool.old_generation_bytes_retained = pool
            .old_generation_bytes_retained
            .saturating_sub(self.retained_bytes);
    }
}

#[derive(Copy, Clone)]
struct ClipBounds {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

fn effective_clip(extent: AtExtent, clip_rect: AtRect) -> ClipBounds {
    if clip_rect == (AtRect { x: 0, y: 0, width: 0, height: 0 }) {
        return ClipBounds {
            x0: 0,
            y0: 0,
            x1: extent.width as usize,
            y1: extent.height as usize,
        };
    }
    if clip_rect.width == 0 || clip_rect.height == 0 {
        return ClipBounds {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        };
    }
    let w = i64::from(extent.width);
    let h = i64::from(extent.height);
    ClipBounds {
        x0: i64::from(clip_rect.x).clamp(0, w) as usize,
        y0: i64::from(clip_rect.y).clamp(0, h) as usize,
        x1: (i64::from(clip_rect.x) + i64::from(clip_rect.width)).clamp(0, w) as usize,
        y1: (i64::from(clip_rect.y) + i64::from(clip_rect.height)).clamp(0, h) as usize,
    }
}

#[inline]
fn mul_div255(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

#[inline]
fn blend_premul_over(dst: &mut [u8], src: [u8; 4]) {
    let sa = src[3];
    if sa == 255 {
        dst.copy_from_slice(&src);
    } else if sa > 0 || src[0] > 0 || src[1] > 0 || src[2] > 0 {
        let inv_a = 255 - sa;
        dst[0] = src[0].saturating_add(mul_div255(dst[0], inv_a));
        dst[1] = src[1].saturating_add(mul_div255(dst[1], inv_a));
        dst[2] = src[2].saturating_add(mul_div255(dst[2], inv_a));
        dst[3] = src[3].saturating_add(mul_div255(dst[3], inv_a));
    }
}

fn draw_bg_rect(pixels: &mut [u8], surface_width: u32, clip: ClipBounds, bg: &AtBgRect) {
    if bg.rect.width == 0 || bg.rect.height == 0 || clip.x0 >= clip.x1 || clip.y0 >= clip.y1 {
        return;
    }
    let [r, g, b, a] = bg.color_rgba.to_ne_bytes();
    if a == 0 {
        return;
    }

    let x_start = i64::from(bg.rect.x).max(clip.x0 as i64) as usize;
    let y_start = i64::from(bg.rect.y).max(clip.y0 as i64) as usize;
    let x_end = (i64::from(bg.rect.x) + i64::from(bg.rect.width))
        .clamp(clip.x0 as i64, clip.x1 as i64) as usize;
    let y_end = (i64::from(bg.rect.y) + i64::from(bg.rect.height))
        .clamp(clip.y0 as i64, clip.y1 as i64) as usize;
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let stride = (surface_width as usize) * 4;
    if a == 255 {
        let color_bytes = [r, g, b, 255];
        for y in y_start..y_end {
            let row = y * stride;
            for x in x_start..x_end {
                let offset = row + x * 4;
                pixels[offset..offset + 4].copy_from_slice(&color_bytes);
            }
        }
    } else {
        let src = [
            mul_div255(r, a),
            mul_div255(g, a),
            mul_div255(b, a),
            a,
        ];
        for y in y_start..y_end {
            let row = y * stride;
            for x in x_start..x_end {
                let offset = row + x * 4;
                blend_premul_over(&mut pixels[offset..offset + 4], src);
            }
        }
    }
}

fn draw_text_run(
    pixels: &mut [u8],
    surface_width: u32,
    clip: ClipBounds,
    resources: &ResourceStore,
    run: &AtTextRun,
) {
    if clip.x0 >= clip.x1 || clip.y0 >= clip.y1 {
        return;
    }
    let Some(glyph) = resources.glyphs.get(&(run.font_id, run.glyph_index)) else {
        return;
    };
    if glyph.width == 0 || glyph.height == 0 {
        return;
    }

    let x_start = i64::from(run.x).max(clip.x0 as i64);
    let y_start = i64::from(run.y).max(clip.y0 as i64);
    let x_end = (i64::from(run.x) + i64::from(glyph.width)).min(clip.x1 as i64);
    let y_end = (i64::from(run.y) + i64::from(glyph.height)).min(clip.y1 as i64);
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let stride = (surface_width as usize) * 4;
    let glyph_w = glyph.width as usize;

    match glyph.format {
        AtGlyphFormat::MonochromeMask => {
            let [cr, cg, cb, ca] = run.color_rgba.to_ne_bytes();
            if ca == 0 {
                return;
            }
            for dy in y_start..y_end {
                let gy = (dy - i64::from(run.y)) as usize;
                let dst_row = (dy as usize) * stride;
                let src_row = gy * glyph_w;
                for dx in x_start..x_end {
                    let gx = (dx - i64::from(run.x)) as usize;
                    let cov = glyph.data[src_row + gx];
                    if cov == 0 {
                        continue;
                    }
                    let eff_a = mul_div255(ca, cov);
                    if eff_a == 0 {
                        continue;
                    }
                    let src = [
                        mul_div255(cr, eff_a),
                        mul_div255(cg, eff_a),
                        mul_div255(cb, eff_a),
                        eff_a,
                    ];
                    let offset = dst_row + (dx as usize) * 4;
                    blend_premul_over(&mut pixels[offset..offset + 4], src);
                }
            }
        }
        AtGlyphFormat::ColorRgba8 => {
            let mod_a = if run.color_rgba == 0 {
                255
            } else {
                run.color_rgba.to_ne_bytes()[3]
            };
            if mod_a == 0 {
                return;
            }
            for dy in y_start..y_end {
                let gy = (dy - i64::from(run.y)) as usize;
                let dst_row = (dy as usize) * stride;
                let src_row = gy * glyph_w * 4;
                for dx in x_start..x_end {
                    let gx = (dx - i64::from(run.x)) as usize;
                    let s_off = src_row + gx * 4;
                    let mut src = [
                        glyph.data[s_off],
                        glyph.data[s_off + 1],
                        glyph.data[s_off + 2],
                        glyph.data[s_off + 3],
                    ];
                    if mod_a < 255 {
                        src[0] = mul_div255(src[0], mod_a);
                        src[1] = mul_div255(src[1], mod_a);
                        src[2] = mul_div255(src[2], mod_a);
                        src[3] = mul_div255(src[3], mod_a);
                    }
                    let offset = dst_row + (dx as usize) * 4;
                    blend_premul_over(&mut pixels[offset..offset + 4], src);
                }
            }
        }
    }
}

fn draw_image_run(
    pixels: &mut [u8],
    surface_width: u32,
    clip: ClipBounds,
    resources: &ResourceStore,
    run: &AtImageRun,
) {
    if run.dst_rect.width == 0
        || run.dst_rect.height == 0
        || run.src_rect.width == 0
        || run.src_rect.height == 0
        || clip.x0 >= clip.x1
        || clip.y0 >= clip.y1
    {
        return;
    }
    let Some(img) = resources.images.get(&run.image_id) else {
        return;
    };
    if img.width == 0 || img.height == 0 {
        return;
    }

    let x_start = i64::from(run.dst_rect.x).max(clip.x0 as i64);
    let y_start = i64::from(run.dst_rect.y).max(clip.y0 as i64);
    let x_end = (i64::from(run.dst_rect.x) + i64::from(run.dst_rect.width)).min(clip.x1 as i64);
    let y_end = (i64::from(run.dst_rect.y) + i64::from(run.dst_rect.height)).min(clip.y1 as i64);
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let dst_stride = (surface_width as usize) * 4;
    let src_stride = img.stride as usize;
    let dst_w = u64::from(run.dst_rect.width);
    let dst_h = u64::from(run.dst_rect.height);
    let src_w = u64::from(run.src_rect.width);
    let src_h = u64::from(run.src_rect.height);
    let img_w = i64::from(img.width);
    let img_h = i64::from(img.height);
    let is_bgra = img.format == AtPixelFormat::Bgra8;

    for dy in y_start..y_end {
        let rel_y = (dy - i64::from(run.dst_rect.y)) as u64;
        let sy = i64::from(run.src_rect.y) + ((rel_y * src_h) / dst_h) as i64;
        if sy < 0 || sy >= img_h {
            continue;
        }
        let dst_row = (dy as usize) * dst_stride;
        let src_row = (sy as usize) * src_stride;

        for dx in x_start..x_end {
            let rel_x = (dx - i64::from(run.dst_rect.x)) as u64;
            let sx = i64::from(run.src_rect.x) + ((rel_x * src_w) / dst_w) as i64;
            if sx < 0 || sx >= img_w {
                continue;
            }
            let s_off = src_row + (sx as usize) * 4;
            if s_off + 4 > img.data.len() {
                continue;
            }
            let src = if is_bgra {
                [
                    img.data[s_off + 2],
                    img.data[s_off + 1],
                    img.data[s_off],
                    img.data[s_off + 3],
                ]
            } else {
                [
                    img.data[s_off],
                    img.data[s_off + 1],
                    img.data[s_off + 2],
                    img.data[s_off + 3],
                ]
            };
            let d_off = dst_row + (dx as usize) * 4;
            blend_premul_over(&mut pixels[d_off..d_off + 4], src);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_size_rejects_invalid_extents_before_vulkan() {
        let valid = AtExtent {
            width: 4096,
            height: 4096,
        };
        assert_eq!(frame_size(valid), Ok(MAX_FRAME_BYTES));
        for extent in [
            AtExtent {
                width: 0,
                height: 1,
            },
            AtExtent {
                width: u32::MAX,
                height: 1,
            },
            AtExtent {
                width: 4096,
                height: 4097,
            },
        ] {
            assert_eq!(frame_size(extent), Err(AtResult::InvalidArgument));
            let desc = AtSurfaceDesc {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
                surface_id: 1,
                initial_extent: extent,
                scale_factor: 1.0,
                max_buffer_count: 1,
                flags: 0,
            };
            assert_eq!(
                Surface::new(
                    &desc,
                    None,
                    false,
                    Arc::new(RwLock::new(ResourceStore::default()))
                )
                .err(),
                Some(AtResult::InvalidArgument)
            );
        }
    }

    #[test]
    fn cancelled_opaque_pool_lease_releases_after_surface_destroy() {
        let desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 31,
            initial_extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        // No GPU target here: this covers pool cancellation, not Vulkan/GTK target lifetime.
        let surface = Surface::new_for_renderer(
            &desc,
            None,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            Arc::new(RwLock::new(ResourceStore::default())),
            Arc::new(RendererAccounting::default()),
        )
        .unwrap();
        let pool = Arc::clone(&surface.pool);
        let accounting = Arc::clone(&surface.accounting);
        {
            let mut guard = pool.lock().unwrap();
            let slot = &mut guard.slots[0];
            slot.state = AtSlotState::Exported;
            slot.allocated = true;
            slot.allocation_generation = 1;
            slot.lease_id = 7;
            slot.sequence = 8;
            guard.active_leases = 1;
        }
        let lease = OpaqueFdFrameLease {
            surface_id: 31,
            sequence: 8,
            resize_generation: surface.resize_generation,
            allocation_generation: 1,
            import_generation: 1,
            lease_id: 7,
            slot_index: 0,
            extent: desc.initial_extent,
            scale_factor: 1.0,
            pixel_format: AtPixelFormat::Rgba8 as u32,
            vulkan_format: AT_VK_FORMAT_R8G8B8A8_UNORM,
            gl_internal_format: AT_GL_RGBA8,
            tiling: AtImageTiling::Optimal as u32,
            dedicated_allocation: 0,
            device_uuid: [0; 16],
            allocation_size: 0,
            binding_offset: 0,
            memory_fd: None,
            producer_sync_kind: AtSyncHandleKind::None as u32,
            producer_sync_fd: None,
            consumer_sync_kind: AtSyncHandleKind::None as u32,
            consumer_sync_fd: None,
            src_queue_family_index: 0,
            dst_queue_family_index: AT_QUEUE_FAMILY_EXTERNAL,
            damage_rects: Vec::new(),
            retained_bytes: 0,
            pool: Arc::clone(&pool),
            accounting,
            exported_fd_count: 0,
        };
        let completion = AtConsumerCompletion {
            surface_id: 31,
            resize_generation: lease.resize_generation,
            allocation_generation: 1,
            sequence: 8,
            lease_id: 7,
            cancelled: 1,
            ..AtConsumerCompletion::default()
        };
        lease.notify_consumer_done(&completion).unwrap();
        {
            let guard = pool.lock().unwrap();
            assert!(
                guard.slots[0]
                    .pending_consumer_sync
                    .as_ref()
                    .unwrap()
                    .cancelled
            );
            assert_eq!(guard.slots[0].state, AtSlotState::ConsumerRetiring);
        }
        drop(surface);
        // GTK can finalize a texture on a consumer thread after producer teardown.
        std::thread::spawn(move || {
            lease.notify_consumer_done(&completion).unwrap();
            drop(lease);
        })
        .join()
        .unwrap();
        let guard = pool.lock().unwrap();
        assert!(guard.destroyed);
        assert_eq!(guard.active_leases, 0);
        assert_eq!(guard.open_fds, 0);
    }

    #[test]
    fn rejected_resize_preserves_ready_frame_and_lease() {
        let pool = Arc::new(Mutex::new(SurfacePoolState {
            surface_id: 1,
            extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            resize_generation: 7,
            sequence_counter: 10,
            lease_counter: 1,
            max_buffers: 1,
            slots: vec![SurfaceSlot {
                key: AllocationKey {
                    surface_id: 1,
                    slot_index: 0,
                    resize_generation: 7,
                },
                allocation_generation: 1,
                import_generation: 0,
                state: AtSlotState::ProducerReady,
                allocated: true,
                width: 4,
                height: 4,
                sequence: 10,
                lease_id: 1,
                memory_data: Some(vec![9; 64]),
                rendered_via_opaque_fd: false,
                rendered_via_dmabuf: false,
                damage_rects: vec![AtRect {
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 4,
                }],
                full_damage: true,
                host_bytes: 64,
                device_bytes: 0,
                pending_consumer_sync: None,
            }],
            ready_queue: VecDeque::from([0]),
            active_leases: 0,
            coalesced_frames: 0,
            dropped_frames: 0,
            full_redraw_fallbacks: 0,
            open_fds: 0,
            host_bytes_allocated: 64,
            device_bytes_allocated: 0,
            old_generation_bytes_retained: 0,
            live_lease_ids: Vec::new(),
            destroyed: false,
        }));
        let mut surface = Surface {
            surface_id: 1,
            extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            resize_generation: 7,
            sequence_counter: 10,
            max_buffers: 1,
            flags: 0,
            use_opaque_fd: false,
            require_opaque_fd: false,
            use_dmabuf: false,
            require_dmabuf: false,
            require_vulkan: false,
            strict_no_backend_fallback: false,
            strict_no_transport_fallback: false,
            pool: Arc::clone(&pool),
            accounting: Arc::new(RendererAccounting::default()),
            vulkan_pipeline: None,
            vulkan_target: None,
            opaque_fd_targets: [None, None, None],
            retired_opaque_targets: Vec::new(),
            dmabuf_targets: [None, None, None],
            retired_dmabuf_targets: Vec::new(),
            retired_pipelines: Vec::new(),
            resources: Arc::new(RwLock::new(ResourceStore::default())),
            shared_route_policy: None,
            last_observed_policy: None,
            pending_producer_syncs: [None, None, None],
        };
        let pixels = {
            let guard = surface.pool.lock().unwrap();
            guard.slots[0].memory_data.as_ref().unwrap().as_ptr()
        };
        for extent in [
            AtExtent {
                width: 0,
                height: 1,
            },
            AtExtent {
                width: u32::MAX,
                height: 1,
            },
            AtExtent {
                width: 4096,
                height: 4097,
            },
        ] {
            assert_eq!(surface.resize(&extent), Err(AtResult::InvalidArgument));
            assert_eq!(
                surface.extent,
                AtExtent {
                    width: 4,
                    height: 4
                }
            );
            assert_eq!(surface.resize_generation, 7);
            let guard = surface.pool.lock().unwrap();
            assert_eq!(guard.ready_queue, VecDeque::from([0]));
            assert_eq!(guard.slots[0].state, AtSlotState::ProducerReady);
            assert_eq!(
                guard.slots[0].memory_data.as_ref().unwrap().as_ptr(),
                pixels
            );
            assert_eq!(guard.slots[0].memory_data.as_ref().unwrap(), &vec![9; 64]);
            assert_eq!(guard.slots[0].damage_rects.len(), 1);
        }
    }

    #[test]
    fn slot_state_transitions_enforce_lifecycle() {
        assert_eq!(
            validate_slot_transition(AtSlotState::Free, AtSlotState::VkRecording),
            Ok(AtSlotState::VkRecording)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::VkRecording, AtSlotState::VkSubmitted),
            Ok(AtSlotState::VkSubmitted)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::VkSubmitted, AtSlotState::ProducerReady),
            Ok(AtSlotState::ProducerReady)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::ProducerReady, AtSlotState::Exported),
            Ok(AtSlotState::Exported)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::Exported, AtSlotState::ConsumerRetiring),
            Ok(AtSlotState::ConsumerRetiring)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::ConsumerRetiring, AtSlotState::VkReacquired),
            Ok(AtSlotState::VkReacquired)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::VkReacquired, AtSlotState::VkRecording),
            Ok(AtSlotState::VkRecording)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::Free, AtSlotState::Exported),
            Err(AtResult::InvalidArgument)
        );
        assert_eq!(
            validate_slot_transition(AtSlotState::Quarantined, AtSlotState::VkRecording),
            Err(AtResult::InvalidArgument)
        );
    }
}
