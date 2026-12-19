// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! D2 offscreen Vulkan pipeline foundation.
//!
//! Provides Vulkan instance/device initialization, physical device selection,
//! offscreen render pass, color attachment format translation (Bgra8 / Rgba8),
//! offscreen framebuffer allocation, host-visible readback, and clear pass execution.

use crate::abi::{
    dup_fd_cloexec, AtBgRect, AtCapabilityRejectReason, AtContentBackend, AtGlContextProbe,
    AtGlyphFormat, AtGtkRendererKind, AtImageRun, AtImageTiling, AtPixelFormat, AtRect,
    AtRendererCapabilities, AtResult, AtRouteMode, AtRoutePolicy, AtSyncHandleKind, AtTextRun,
    AtTransportKind, AT_DEFAULT_MAX_BUFFER_POOL, AT_GL_RGBA8,
};
use crate::surface::{StoredGlyph, StoredImage};
use ash::vk;
use ash::{Device, Entry, Instance};
use std::ffi::CStr;
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const MAX_QUARANTINED_BATCHES: usize = 16;
pub const MAX_OPEN_FDS: u32 = 64;
pub const DEFAULT_FENCE_WAIT_TIMEOUT_NS: u64 = 5_000_000_000;

// DRM format modifier codes used for DMA-BUF export. `MOD_LINEAR` (0) is the
// driver-independent linear layout requested for offscreen slot targets.
pub const DRM_FORMAT_MOD_LINEAR: u64 = 0;
pub const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
// DRM fourcc codes (little-endian byte order):
// - VK_FORMAT_R8G8B8A8_UNORM ([R,G,B,A] in memory) == DRM_FORMAT_ABGR8888 ('A','B','2','4').
// - VK_FORMAT_B8G8R8A8_UNORM ([B,G,R,A] in memory) == DRM_FORMAT_ARGB8888 ('A','R','2','4').
pub const DRM_FORMAT_ABGR8888: u32 = 0x3432_4241;
pub const DRM_FORMAT_ARGB8888: u32 = 0x3432_5241;

// Compiled from src/shaders/image.frag with glslangValidator -V.
const IMAGE_FRAG_SPV: &[u32] = &[
    0x07230203, 0x00010000, 0x0008000b, 0x00000098, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0007000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000d, 0x0000008b, 0x00030010,
    0x00000004, 0x00000007, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d,
    0x00000000, 0x00030005, 0x00000009, 0x00000070, 0x00060005, 0x0000000d, 0x465f6c67, 0x43676172,
    0x64726f6f, 0x00000000, 0x00040005, 0x00000014, 0x67616d49, 0x00000065, 0x00050006, 0x00000014,
    0x00000000, 0x6769726f, 0x00006e69, 0x00050006, 0x00000014, 0x00000001, 0x657a6973, 0x00000000,
    0x00070006, 0x00000014, 0x00000002, 0x73756e75, 0x635f6465, 0x726f6c6f, 0x00000000, 0x00070006,
    0x00000014, 0x00000003, 0x72756f73, 0x6f5f6563, 0x69676972, 0x0000006e, 0x00060006, 0x00000014,
    0x00000004, 0x72756f73, 0x735f6563, 0x00657a69, 0x00070006, 0x00000014, 0x00000005, 0x69727473,
    0x775f6564, 0x7364726f, 0x00000000, 0x00070006, 0x00000014, 0x00000006, 0x70617773, 0x6465725f,
    0x756c625f, 0x00000065, 0x00040005, 0x00000016, 0x67616d69, 0x00000065, 0x00030005, 0x00000044,
    0x00000078, 0x00030005, 0x00000055, 0x00000079, 0x00040005, 0x00000063, 0x756c6176, 0x00000065,
    0x00040005, 0x00000065, 0x65786950, 0x0000736c, 0x00050006, 0x00000065, 0x00000000, 0x64726f77,
    0x00000073, 0x00040005, 0x00000067, 0x65786970, 0x0000736c, 0x00040005, 0x00000073, 0x6f6c6f63,
    0x00000072, 0x00050005, 0x0000008b, 0x5f74756f, 0x6f6c6f63, 0x00000072, 0x00040047, 0x0000000d,
    0x0000000b, 0x0000000f, 0x00030047, 0x00000014, 0x00000002, 0x00050048, 0x00000014, 0x00000000,
    0x00000023, 0x00000000, 0x00050048, 0x00000014, 0x00000001, 0x00000023, 0x00000008, 0x00050048,
    0x00000014, 0x00000002, 0x00000023, 0x00000010, 0x00050048, 0x00000014, 0x00000003, 0x00000023,
    0x00000020, 0x00050048, 0x00000014, 0x00000004, 0x00000023, 0x00000028, 0x00050048, 0x00000014,
    0x00000005, 0x00000023, 0x00000030, 0x00050048, 0x00000014, 0x00000006, 0x00000023, 0x00000034,
    0x00040047, 0x00000064, 0x00000006, 0x00000004, 0x00030047, 0x00000065, 0x00000003, 0x00040048,
    0x00000065, 0x00000000, 0x00000018, 0x00050048, 0x00000065, 0x00000000, 0x00000023, 0x00000000,
    0x00030047, 0x00000067, 0x00000018, 0x00040047, 0x00000067, 0x00000021, 0x00000000, 0x00040047,
    0x00000067, 0x00000022, 0x00000000, 0x00040047, 0x0000008b, 0x0000001e, 0x00000000, 0x00020013,
    0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00040015, 0x00000006, 0x00000020, 0x00000001,
    0x00040017, 0x00000007, 0x00000006, 0x00000002, 0x00040020, 0x00000008, 0x00000007, 0x00000007,
    0x00030016, 0x0000000a, 0x00000020, 0x00040017, 0x0000000b, 0x0000000a, 0x00000004, 0x00040020,
    0x0000000c, 0x00000001, 0x0000000b, 0x0004003b, 0x0000000c, 0x0000000d, 0x00000001, 0x00040017,
    0x0000000e, 0x0000000a, 0x00000002, 0x00040015, 0x00000012, 0x00000020, 0x00000000, 0x00040017,
    0x00000013, 0x00000012, 0x00000002, 0x0009001e, 0x00000014, 0x00000007, 0x00000013, 0x0000000b,
    0x00000007, 0x00000013, 0x00000012, 0x00000012, 0x00040020, 0x00000015, 0x00000009, 0x00000014,
    0x0004003b, 0x00000015, 0x00000016, 0x00000009, 0x0004002b, 0x00000006, 0x00000017, 0x00000000,
    0x00040020, 0x00000018, 0x00000009, 0x00000007, 0x00020014, 0x0000001c, 0x0004002b, 0x00000012,
    0x0000001d, 0x00000000, 0x00040020, 0x0000001e, 0x00000007, 0x00000006, 0x0004002b, 0x00000012,
    0x00000025, 0x00000001, 0x0004002b, 0x00000006, 0x0000002f, 0x00000001, 0x00040020, 0x00000030,
    0x00000009, 0x00000012, 0x00040020, 0x00000043, 0x00000007, 0x00000012, 0x0004002b, 0x00000006,
    0x00000045, 0x00000003, 0x00040020, 0x00000046, 0x00000009, 0x00000006, 0x0004002b, 0x00000006,
    0x0000004d, 0x00000004, 0x0003001d, 0x00000064, 0x00000012, 0x0003001e, 0x00000065, 0x00000064,
    0x00040020, 0x00000066, 0x00000002, 0x00000065, 0x0004003b, 0x00000066, 0x00000067, 0x00000002,
    0x0004002b, 0x00000006, 0x00000069, 0x00000005, 0x00040020, 0x0000006f, 0x00000002, 0x00000012,
    0x00040020, 0x00000072, 0x00000007, 0x0000000b, 0x0004002b, 0x00000012, 0x00000075, 0x000000ff,
    0x0004002b, 0x00000006, 0x00000079, 0x00000008, 0x0004002b, 0x00000006, 0x0000007e, 0x00000010,
    0x0004002b, 0x00000006, 0x00000083, 0x00000018, 0x0004002b, 0x0000000a, 0x00000087, 0x437f0000,
    0x00040020, 0x0000008a, 0x00000003, 0x0000000b, 0x0004003b, 0x0000008a, 0x0000008b, 0x00000003,
    0x0004002b, 0x00000006, 0x0000008c, 0x00000006, 0x00050036, 0x00000002, 0x00000004, 0x00000000,
    0x00000003, 0x000200f8, 0x00000005, 0x0004003b, 0x00000008, 0x00000009, 0x00000007, 0x0004003b,
    0x00000043, 0x00000044, 0x00000007, 0x0004003b, 0x00000043, 0x00000055, 0x00000007, 0x0004003b,
    0x00000043, 0x00000063, 0x00000007, 0x0004003b, 0x00000072, 0x00000073, 0x00000007, 0x0004003b,
    0x00000072, 0x00000090, 0x00000007, 0x0004003d, 0x0000000b, 0x0000000f, 0x0000000d, 0x0007004f,
    0x0000000e, 0x00000010, 0x0000000f, 0x0000000f, 0x00000000, 0x00000001, 0x0004006e, 0x00000007,
    0x00000011, 0x00000010, 0x00050041, 0x00000018, 0x00000019, 0x00000016, 0x00000017, 0x0004003d,
    0x00000007, 0x0000001a, 0x00000019, 0x00050082, 0x00000007, 0x0000001b, 0x00000011, 0x0000001a,
    0x0003003e, 0x00000009, 0x0000001b, 0x00050041, 0x0000001e, 0x0000001f, 0x00000009, 0x0000001d,
    0x0004003d, 0x00000006, 0x00000020, 0x0000001f, 0x000500b1, 0x0000001c, 0x00000021, 0x00000020,
    0x00000017, 0x000400a8, 0x0000001c, 0x00000022, 0x00000021, 0x000300f7, 0x00000024, 0x00000000,
    0x000400fa, 0x00000022, 0x00000023, 0x00000024, 0x000200f8, 0x00000023, 0x00050041, 0x0000001e,
    0x00000026, 0x00000009, 0x00000025, 0x0004003d, 0x00000006, 0x00000027, 0x00000026, 0x000500b1,
    0x0000001c, 0x00000028, 0x00000027, 0x00000017, 0x000200f9, 0x00000024, 0x000200f8, 0x00000024,
    0x000700f5, 0x0000001c, 0x00000029, 0x00000021, 0x00000005, 0x00000028, 0x00000023, 0x000400a8,
    0x0000001c, 0x0000002a, 0x00000029, 0x000300f7, 0x0000002c, 0x00000000, 0x000400fa, 0x0000002a,
    0x0000002b, 0x0000002c, 0x000200f8, 0x0000002b, 0x00050041, 0x0000001e, 0x0000002d, 0x00000009,
    0x0000001d, 0x0004003d, 0x00000006, 0x0000002e, 0x0000002d, 0x00060041, 0x00000030, 0x00000031,
    0x00000016, 0x0000002f, 0x0000001d, 0x0004003d, 0x00000012, 0x00000032, 0x00000031, 0x0004007c,
    0x00000006, 0x00000033, 0x00000032, 0x000500af, 0x0000001c, 0x00000034, 0x0000002e, 0x00000033,
    0x000200f9, 0x0000002c, 0x000200f8, 0x0000002c, 0x000700f5, 0x0000001c, 0x00000035, 0x00000029,
    0x00000024, 0x00000034, 0x0000002b, 0x000400a8, 0x0000001c, 0x00000036, 0x00000035, 0x000300f7,
    0x00000038, 0x00000000, 0x000400fa, 0x00000036, 0x00000037, 0x00000038, 0x000200f8, 0x00000037,
    0x00050041, 0x0000001e, 0x00000039, 0x00000009, 0x00000025, 0x0004003d, 0x00000006, 0x0000003a,
    0x00000039, 0x00060041, 0x00000030, 0x0000003b, 0x00000016, 0x0000002f, 0x00000025, 0x0004003d,
    0x00000012, 0x0000003c, 0x0000003b, 0x0004007c, 0x00000006, 0x0000003d, 0x0000003c, 0x000500af,
    0x0000001c, 0x0000003e, 0x0000003a, 0x0000003d, 0x000200f9, 0x00000038, 0x000200f8, 0x00000038,
    0x000700f5, 0x0000001c, 0x0000003f, 0x00000035, 0x0000002c, 0x0000003e, 0x00000037, 0x000300f7,
    0x00000041, 0x00000000, 0x000400fa, 0x0000003f, 0x00000040, 0x00000041, 0x000200f8, 0x00000040,
    0x000100fc, 0x000200f8, 0x00000041, 0x00060041, 0x00000046, 0x00000047, 0x00000016, 0x00000045,
    0x0000001d, 0x0004003d, 0x00000006, 0x00000048, 0x00000047, 0x0004007c, 0x00000012, 0x00000049,
    0x00000048, 0x00050041, 0x0000001e, 0x0000004a, 0x00000009, 0x0000001d, 0x0004003d, 0x00000006,
    0x0000004b, 0x0000004a, 0x0004007c, 0x00000012, 0x0000004c, 0x0000004b, 0x00060041, 0x00000030,
    0x0000004e, 0x00000016, 0x0000004d, 0x0000001d, 0x0004003d, 0x00000012, 0x0000004f, 0x0000004e,
    0x00050084, 0x00000012, 0x00000050, 0x0000004c, 0x0000004f, 0x00060041, 0x00000030, 0x00000051,
    0x00000016, 0x0000002f, 0x0000001d, 0x0004003d, 0x00000012, 0x00000052, 0x00000051, 0x00050086,
    0x00000012, 0x00000053, 0x00000050, 0x00000052, 0x00050080, 0x00000012, 0x00000054, 0x00000049,
    0x00000053, 0x0003003e, 0x00000044, 0x00000054, 0x00060041, 0x00000046, 0x00000056, 0x00000016,
    0x00000045, 0x00000025, 0x0004003d, 0x00000006, 0x00000057, 0x00000056, 0x0004007c, 0x00000012,
    0x00000058, 0x00000057, 0x00050041, 0x0000001e, 0x00000059, 0x00000009, 0x00000025, 0x0004003d,
    0x00000006, 0x0000005a, 0x00000059, 0x0004007c, 0x00000012, 0x0000005b, 0x0000005a, 0x00060041,
    0x00000030, 0x0000005c, 0x00000016, 0x0000004d, 0x00000025, 0x0004003d, 0x00000012, 0x0000005d,
    0x0000005c, 0x00050084, 0x00000012, 0x0000005e, 0x0000005b, 0x0000005d, 0x00060041, 0x00000030,
    0x0000005f, 0x00000016, 0x0000002f, 0x00000025, 0x0004003d, 0x00000012, 0x00000060, 0x0000005f,
    0x00050086, 0x00000012, 0x00000061, 0x0000005e, 0x00000060, 0x00050080, 0x00000012, 0x00000062,
    0x00000058, 0x00000061, 0x0003003e, 0x00000055, 0x00000062, 0x0004003d, 0x00000012, 0x00000068,
    0x00000055, 0x00050041, 0x00000030, 0x0000006a, 0x00000016, 0x00000069, 0x0004003d, 0x00000012,
    0x0000006b, 0x0000006a, 0x00050084, 0x00000012, 0x0000006c, 0x00000068, 0x0000006b, 0x0004003d,
    0x00000012, 0x0000006d, 0x00000044, 0x00050080, 0x00000012, 0x0000006e, 0x0000006c, 0x0000006d,
    0x00060041, 0x0000006f, 0x00000070, 0x00000067, 0x00000017, 0x0000006e, 0x0004003d, 0x00000012,
    0x00000071, 0x00000070, 0x0003003e, 0x00000063, 0x00000071, 0x0004003d, 0x00000012, 0x00000074,
    0x00000063, 0x000500c7, 0x00000012, 0x00000076, 0x00000074, 0x00000075, 0x00040070, 0x0000000a,
    0x00000077, 0x00000076, 0x0004003d, 0x00000012, 0x00000078, 0x00000063, 0x000500c2, 0x00000012,
    0x0000007a, 0x00000078, 0x00000079, 0x000500c7, 0x00000012, 0x0000007b, 0x0000007a, 0x00000075,
    0x00040070, 0x0000000a, 0x0000007c, 0x0000007b, 0x0004003d, 0x00000012, 0x0000007d, 0x00000063,
    0x000500c2, 0x00000012, 0x0000007f, 0x0000007d, 0x0000007e, 0x000500c7, 0x00000012, 0x00000080,
    0x0000007f, 0x00000075, 0x00040070, 0x0000000a, 0x00000081, 0x00000080, 0x0004003d, 0x00000012,
    0x00000082, 0x00000063, 0x000500c2, 0x00000012, 0x00000084, 0x00000082, 0x00000083, 0x00040070,
    0x0000000a, 0x00000085, 0x00000084, 0x00070050, 0x0000000b, 0x00000086, 0x00000077, 0x0000007c,
    0x00000081, 0x00000085, 0x00070050, 0x0000000b, 0x00000088, 0x00000087, 0x00000087, 0x00000087,
    0x00000087, 0x00050088, 0x0000000b, 0x00000089, 0x00000086, 0x00000088, 0x0003003e, 0x00000073,
    0x00000089, 0x00050041, 0x00000030, 0x0000008d, 0x00000016, 0x0000008c, 0x0004003d, 0x00000012,
    0x0000008e, 0x0000008d, 0x000500ab, 0x0000001c, 0x0000008f, 0x0000008e, 0x0000001d, 0x000300f7,
    0x00000092, 0x00000000, 0x000400fa, 0x0000008f, 0x00000091, 0x00000095, 0x000200f8, 0x00000091,
    0x0004003d, 0x0000000b, 0x00000093, 0x00000073, 0x0009004f, 0x0000000b, 0x00000094, 0x00000093,
    0x00000093, 0x00000002, 0x00000001, 0x00000000, 0x00000003, 0x0003003e, 0x00000090, 0x00000094,
    0x000200f9, 0x00000092, 0x000200f8, 0x00000095, 0x0004003d, 0x0000000b, 0x00000096, 0x00000073,
    0x0003003e, 0x00000090, 0x00000096, 0x000200f9, 0x00000092, 0x000200f8, 0x00000092, 0x0004003d,
    0x0000000b, 0x00000097, 0x00000090, 0x0003003e, 0x0000008b, 0x00000097, 0x000100fd, 0x00010038,
];

// Compiled from src/shaders/mask.vert with glslangValidator -V.
const MASK_VERT_SPV: &[u32] = &[
    0x07230203, 0x00010000, 0x0008000b, 0x0000002b, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0007000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000c, 0x0000001d, 0x00030003,
    0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d, 0x00000000, 0x00030005, 0x00000009,
    0x00736f70, 0x00060005, 0x0000000c, 0x565f6c67, 0x65747265, 0x646e4978, 0x00007865, 0x00060005,
    0x0000001b, 0x505f6c67, 0x65567265, 0x78657472, 0x00000000, 0x00060006, 0x0000001b, 0x00000000,
    0x505f6c67, 0x7469736f, 0x006e6f69, 0x00070006, 0x0000001b, 0x00000001, 0x505f6c67, 0x746e696f,
    0x657a6953, 0x00000000, 0x00070006, 0x0000001b, 0x00000002, 0x435f6c67, 0x4470696c, 0x61747369,
    0x0065636e, 0x00070006, 0x0000001b, 0x00000003, 0x435f6c67, 0x446c6c75, 0x61747369, 0x0065636e,
    0x00030005, 0x0000001d, 0x00000000, 0x00040047, 0x0000000c, 0x0000000b, 0x0000002a, 0x00030047,
    0x0000001b, 0x00000002, 0x00050048, 0x0000001b, 0x00000000, 0x0000000b, 0x00000000, 0x00050048,
    0x0000001b, 0x00000001, 0x0000000b, 0x00000001, 0x00050048, 0x0000001b, 0x00000002, 0x0000000b,
    0x00000003, 0x00050048, 0x0000001b, 0x00000003, 0x0000000b, 0x00000004, 0x00020013, 0x00000002,
    0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007,
    0x00000006, 0x00000002, 0x00040020, 0x00000008, 0x00000007, 0x00000007, 0x00040015, 0x0000000a,
    0x00000020, 0x00000001, 0x00040020, 0x0000000b, 0x00000001, 0x0000000a, 0x0004003b, 0x0000000b,
    0x0000000c, 0x00000001, 0x0004002b, 0x0000000a, 0x0000000e, 0x00000001, 0x0004002b, 0x0000000a,
    0x00000010, 0x00000002, 0x00040017, 0x00000017, 0x00000006, 0x00000004, 0x00040015, 0x00000018,
    0x00000020, 0x00000000, 0x0004002b, 0x00000018, 0x00000019, 0x00000001, 0x0004001c, 0x0000001a,
    0x00000006, 0x00000019, 0x0006001e, 0x0000001b, 0x00000017, 0x00000006, 0x0000001a, 0x0000001a,
    0x00040020, 0x0000001c, 0x00000003, 0x0000001b, 0x0004003b, 0x0000001c, 0x0000001d, 0x00000003,
    0x0004002b, 0x0000000a, 0x0000001e, 0x00000000, 0x0004002b, 0x00000006, 0x00000020, 0x40000000,
    0x0004002b, 0x00000006, 0x00000022, 0x3f800000, 0x0004002b, 0x00000006, 0x00000025, 0x00000000,
    0x00040020, 0x00000029, 0x00000003, 0x00000017, 0x00050036, 0x00000002, 0x00000004, 0x00000000,
    0x00000003, 0x000200f8, 0x00000005, 0x0004003b, 0x00000008, 0x00000009, 0x00000007, 0x0004003d,
    0x0000000a, 0x0000000d, 0x0000000c, 0x000500c4, 0x0000000a, 0x0000000f, 0x0000000d, 0x0000000e,
    0x000500c7, 0x0000000a, 0x00000011, 0x0000000f, 0x00000010, 0x0004006f, 0x00000006, 0x00000012,
    0x00000011, 0x0004003d, 0x0000000a, 0x00000013, 0x0000000c, 0x000500c7, 0x0000000a, 0x00000014,
    0x00000013, 0x00000010, 0x0004006f, 0x00000006, 0x00000015, 0x00000014, 0x00050050, 0x00000007,
    0x00000016, 0x00000012, 0x00000015, 0x0003003e, 0x00000009, 0x00000016, 0x0004003d, 0x00000007,
    0x0000001f, 0x00000009, 0x0005008e, 0x00000007, 0x00000021, 0x0000001f, 0x00000020, 0x00050050,
    0x00000007, 0x00000023, 0x00000022, 0x00000022, 0x00050083, 0x00000007, 0x00000024, 0x00000021,
    0x00000023, 0x00050051, 0x00000006, 0x00000026, 0x00000024, 0x00000000, 0x00050051, 0x00000006,
    0x00000027, 0x00000024, 0x00000001, 0x00070050, 0x00000017, 0x00000028, 0x00000026, 0x00000027,
    0x00000025, 0x00000022, 0x00050041, 0x00000029, 0x0000002a, 0x0000001d, 0x0000001e, 0x0003003e,
    0x0000002a, 0x00000028, 0x000100fd, 0x00010038,
];

// Compiled from src/shaders/mask.frag with glslangValidator -V.
const MASK_FRAG_SPV: &[u32] = &[
    0x07230203, 0x00010000, 0x0008000b, 0x0000007f, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0007000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000d, 0x00000072, 0x00030010,
    0x00000004, 0x00000007, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d,
    0x00000000, 0x00040005, 0x00000009, 0x65786970, 0x0000006c, 0x00060005, 0x0000000d, 0x465f6c67,
    0x43676172, 0x64726f6f, 0x00000000, 0x00040005, 0x00000014, 0x70796c47, 0x00000068, 0x00050006,
    0x00000014, 0x00000000, 0x6769726f, 0x00006e69, 0x00050006, 0x00000014, 0x00000001, 0x657a6973,
    0x00000000, 0x00050006, 0x00000014, 0x00000002, 0x6f6c6f63, 0x00000072, 0x00040005, 0x00000016,
    0x70796c67, 0x00000068, 0x00040005, 0x00000044, 0x65646e69, 0x00000078, 0x00050005, 0x0000004f,
    0x65766f63, 0x65676172, 0x00000000, 0x00040005, 0x00000051, 0x6b73614d, 0x00000000, 0x00050006,
    0x00000051, 0x00000000, 0x64726f77, 0x00000073, 0x00040005, 0x00000053, 0x6b73616d, 0x00000000,
    0x00040005, 0x00000068, 0x68706c61, 0x00000061, 0x00050005, 0x00000072, 0x5f74756f, 0x6f6c6f63,
    0x00000072, 0x00040047, 0x0000000d, 0x0000000b, 0x0000000f, 0x00030047, 0x00000014, 0x00000002,
    0x00050048, 0x00000014, 0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x00000014, 0x00000001,
    0x00000023, 0x00000008, 0x00050048, 0x00000014, 0x00000002, 0x00000023, 0x00000010, 0x00040047,
    0x00000050, 0x00000006, 0x00000004, 0x00030047, 0x00000051, 0x00000003, 0x00040048, 0x00000051,
    0x00000000, 0x00000018, 0x00050048, 0x00000051, 0x00000000, 0x00000023, 0x00000000, 0x00030047,
    0x00000053, 0x00000018, 0x00040047, 0x00000053, 0x00000021, 0x00000000, 0x00040047, 0x00000053,
    0x00000022, 0x00000000, 0x00040047, 0x00000072, 0x0000001e, 0x00000000, 0x00020013, 0x00000002,
    0x00030021, 0x00000003, 0x00000002, 0x00040015, 0x00000006, 0x00000020, 0x00000001, 0x00040017,
    0x00000007, 0x00000006, 0x00000002, 0x00040020, 0x00000008, 0x00000007, 0x00000007, 0x00030016,
    0x0000000a, 0x00000020, 0x00040017, 0x0000000b, 0x0000000a, 0x00000004, 0x00040020, 0x0000000c,
    0x00000001, 0x0000000b, 0x0004003b, 0x0000000c, 0x0000000d, 0x00000001, 0x00040017, 0x0000000e,
    0x0000000a, 0x00000002, 0x00040015, 0x00000012, 0x00000020, 0x00000000, 0x00040017, 0x00000013,
    0x00000012, 0x00000002, 0x0005001e, 0x00000014, 0x00000007, 0x00000013, 0x0000000b, 0x00040020,
    0x00000015, 0x00000009, 0x00000014, 0x0004003b, 0x00000015, 0x00000016, 0x00000009, 0x0004002b,
    0x00000006, 0x00000017, 0x00000000, 0x00040020, 0x00000018, 0x00000009, 0x00000007, 0x00020014,
    0x0000001c, 0x0004002b, 0x00000012, 0x0000001d, 0x00000000, 0x00040020, 0x0000001e, 0x00000007,
    0x00000006, 0x0004002b, 0x00000012, 0x00000025, 0x00000001, 0x0004002b, 0x00000006, 0x0000002f,
    0x00000001, 0x00040020, 0x00000030, 0x00000009, 0x00000012, 0x00040020, 0x00000043, 0x00000007,
    0x00000012, 0x0003001d, 0x00000050, 0x00000012, 0x0003001e, 0x00000051, 0x00000050, 0x00040020,
    0x00000052, 0x00000002, 0x00000051, 0x0004003b, 0x00000052, 0x00000053, 0x00000002, 0x0004002b,
    0x00000006, 0x00000055, 0x00000002, 0x00040020, 0x00000057, 0x00000002, 0x00000012, 0x0004002b,
    0x00000012, 0x0000005b, 0x00000003, 0x0004002b, 0x00000012, 0x0000005d, 0x00000008, 0x0004002b,
    0x00000012, 0x00000060, 0x000000ff, 0x00040020, 0x00000067, 0x00000007, 0x0000000a, 0x00040020,
    0x00000069, 0x00000009, 0x0000000a, 0x0004002b, 0x0000000a, 0x0000006e, 0x437f0000, 0x00040020,
    0x00000071, 0x00000003, 0x0000000b, 0x0004003b, 0x00000071, 0x00000072, 0x00000003, 0x00040017,
    0x00000073, 0x0000000a, 0x00000003, 0x00040020, 0x00000074, 0x00000009, 0x0000000b, 0x00050036,
    0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005, 0x0004003b, 0x00000008,
    0x00000009, 0x00000007, 0x0004003b, 0x00000043, 0x00000044, 0x00000007, 0x0004003b, 0x00000043,
    0x0000004f, 0x00000007, 0x0004003b, 0x00000067, 0x00000068, 0x00000007, 0x0004003d, 0x0000000b,
    0x0000000f, 0x0000000d, 0x0007004f, 0x0000000e, 0x00000010, 0x0000000f, 0x0000000f, 0x00000000,
    0x00000001, 0x0004006e, 0x00000007, 0x00000011, 0x00000010, 0x00050041, 0x00000018, 0x00000019,
    0x00000016, 0x00000017, 0x0004003d, 0x00000007, 0x0000001a, 0x00000019, 0x00050082, 0x00000007,
    0x0000001b, 0x00000011, 0x0000001a, 0x0003003e, 0x00000009, 0x0000001b, 0x00050041, 0x0000001e,
    0x0000001f, 0x00000009, 0x0000001d, 0x0004003d, 0x00000006, 0x00000020, 0x0000001f, 0x000500b1,
    0x0000001c, 0x00000021, 0x00000020, 0x00000017, 0x000400a8, 0x0000001c, 0x00000022, 0x00000021,
    0x000300f7, 0x00000024, 0x00000000, 0x000400fa, 0x00000022, 0x00000023, 0x00000024, 0x000200f8,
    0x00000023, 0x00050041, 0x0000001e, 0x00000026, 0x00000009, 0x00000025, 0x0004003d, 0x00000006,
    0x00000027, 0x00000026, 0x000500b1, 0x0000001c, 0x00000028, 0x00000027, 0x00000017, 0x000200f9,
    0x00000024, 0x000200f8, 0x00000024, 0x000700f5, 0x0000001c, 0x00000029, 0x00000021, 0x00000005,
    0x00000028, 0x00000023, 0x000400a8, 0x0000001c, 0x0000002a, 0x00000029, 0x000300f7, 0x0000002c,
    0x00000000, 0x000400fa, 0x0000002a, 0x0000002b, 0x0000002c, 0x000200f8, 0x0000002b, 0x00050041,
    0x0000001e, 0x0000002d, 0x00000009, 0x0000001d, 0x0004003d, 0x00000006, 0x0000002e, 0x0000002d,
    0x00060041, 0x00000030, 0x00000031, 0x00000016, 0x0000002f, 0x0000001d, 0x0004003d, 0x00000012,
    0x00000032, 0x00000031, 0x0004007c, 0x00000006, 0x00000033, 0x00000032, 0x000500af, 0x0000001c,
    0x00000034, 0x0000002e, 0x00000033, 0x000200f9, 0x0000002c, 0x000200f8, 0x0000002c, 0x000700f5,
    0x0000001c, 0x00000035, 0x00000029, 0x00000024, 0x00000034, 0x0000002b, 0x000400a8, 0x0000001c,
    0x00000036, 0x00000035, 0x000300f7, 0x00000038, 0x00000000, 0x000400fa, 0x00000036, 0x00000037,
    0x00000038, 0x000200f8, 0x00000037, 0x00050041, 0x0000001e, 0x00000039, 0x00000009, 0x00000025,
    0x0004003d, 0x00000006, 0x0000003a, 0x00000039, 0x00060041, 0x00000030, 0x0000003b, 0x00000016,
    0x0000002f, 0x00000025, 0x0004003d, 0x00000012, 0x0000003c, 0x0000003b, 0x0004007c, 0x00000006,
    0x0000003d, 0x0000003c, 0x000500af, 0x0000001c, 0x0000003e, 0x0000003a, 0x0000003d, 0x000200f9,
    0x00000038, 0x000200f8, 0x00000038, 0x000700f5, 0x0000001c, 0x0000003f, 0x00000035, 0x0000002c,
    0x0000003e, 0x00000037, 0x000300f7, 0x00000041, 0x00000000, 0x000400fa, 0x0000003f, 0x00000040,
    0x00000041, 0x000200f8, 0x00000040, 0x000100fc, 0x000200f8, 0x00000041, 0x00050041, 0x0000001e,
    0x00000045, 0x00000009, 0x00000025, 0x0004003d, 0x00000006, 0x00000046, 0x00000045, 0x0004007c,
    0x00000012, 0x00000047, 0x00000046, 0x00060041, 0x00000030, 0x00000048, 0x00000016, 0x0000002f,
    0x0000001d, 0x0004003d, 0x00000012, 0x00000049, 0x00000048, 0x00050084, 0x00000012, 0x0000004a,
    0x00000047, 0x00000049, 0x00050041, 0x0000001e, 0x0000004b, 0x00000009, 0x0000001d, 0x0004003d,
    0x00000006, 0x0000004c, 0x0000004b, 0x0004007c, 0x00000012, 0x0000004d, 0x0000004c, 0x00050080,
    0x00000012, 0x0000004e, 0x0000004a, 0x0000004d, 0x0003003e, 0x00000044, 0x0000004e, 0x0004003d,
    0x00000012, 0x00000054, 0x00000044, 0x000500c2, 0x00000012, 0x00000056, 0x00000054, 0x00000055,
    0x00060041, 0x00000057, 0x00000058, 0x00000053, 0x00000017, 0x00000056, 0x0004003d, 0x00000012,
    0x00000059, 0x00000058, 0x0004003d, 0x00000012, 0x0000005a, 0x00000044, 0x000500c7, 0x00000012,
    0x0000005c, 0x0000005a, 0x0000005b, 0x00050084, 0x00000012, 0x0000005e, 0x0000005c, 0x0000005d,
    0x000500c2, 0x00000012, 0x0000005f, 0x00000059, 0x0000005e, 0x000500c7, 0x00000012, 0x00000061,
    0x0000005f, 0x00000060, 0x0003003e, 0x0000004f, 0x00000061, 0x0004003d, 0x00000012, 0x00000062,
    0x0000004f, 0x000500aa, 0x0000001c, 0x00000063, 0x00000062, 0x0000001d, 0x000300f7, 0x00000065,
    0x00000000, 0x000400fa, 0x00000063, 0x00000064, 0x00000065, 0x000200f8, 0x00000064, 0x000100fc,
    0x000200f8, 0x00000065, 0x00060041, 0x00000069, 0x0000006a, 0x00000016, 0x00000055, 0x0000005b,
    0x0004003d, 0x0000000a, 0x0000006b, 0x0000006a, 0x0004003d, 0x00000012, 0x0000006c, 0x0000004f,
    0x00040070, 0x0000000a, 0x0000006d, 0x0000006c, 0x00050088, 0x0000000a, 0x0000006f, 0x0000006d,
    0x0000006e, 0x00050085, 0x0000000a, 0x00000070, 0x0000006b, 0x0000006f, 0x0003003e, 0x00000068,
    0x00000070, 0x00050041, 0x00000074, 0x00000075, 0x00000016, 0x00000055, 0x0004003d, 0x0000000b,
    0x00000076, 0x00000075, 0x0008004f, 0x00000073, 0x00000077, 0x00000076, 0x00000076, 0x00000000,
    0x00000001, 0x00000002, 0x0004003d, 0x0000000a, 0x00000078, 0x00000068, 0x0005008e, 0x00000073,
    0x00000079, 0x00000077, 0x00000078, 0x0004003d, 0x0000000a, 0x0000007a, 0x00000068, 0x00050051,
    0x0000000a, 0x0000007b, 0x00000079, 0x00000000, 0x00050051, 0x0000000a, 0x0000007c, 0x00000079,
    0x00000001, 0x00050051, 0x0000000a, 0x0000007d, 0x00000079, 0x00000002, 0x00070050, 0x0000000b,
    0x0000007e, 0x0000007b, 0x0000007c, 0x0000007d, 0x0000007a, 0x0003003e, 0x00000072, 0x0000007e,
    0x000100fd, 0x00010038,
];

/// Translate ARXANT pixel format to Vulkan format.
pub fn pixel_format_to_vk(format: AtPixelFormat) -> Result<vk::Format, AtResult> {
    match format {
        AtPixelFormat::Rgba8 => Ok(vk::Format::R8G8B8A8_UNORM),
        AtPixelFormat::Bgra8 => Ok(vk::Format::B8G8R8A8_UNORM),
        _ => Err(AtResult::Unsupported),
    }
}

/// Translate Vulkan format to ARXANT pixel format.
pub fn vk_format_to_pixel_format(format: vk::Format) -> AtPixelFormat {
    match format {
        vk::Format::R8G8B8A8_UNORM | vk::Format::R8G8B8A8_SRGB => AtPixelFormat::Rgba8,
        vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB => AtPixelFormat::Bgra8,
        _ => AtPixelFormat::Unknown,
    }
}

/// Convert a 32-bit native color into a Vulkan ClearColorValue for the given format.
pub fn clear_color_from_u32(color_rgba: u32, format: AtPixelFormat) -> vk::ClearColorValue {
    let bytes = color_rgba.to_ne_bytes();
    match format {
        AtPixelFormat::Bgra8 => vk::ClearColorValue {
            float32: [
                bytes[2] as f32 / 255.0, // R
                bytes[1] as f32 / 255.0, // G
                bytes[0] as f32 / 255.0, // B
                bytes[3] as f32 / 255.0, // A
            ],
        },
        _ => vk::ClearColorValue {
            float32: [
                bytes[0] as f32 / 255.0, // R
                bytes[1] as f32 / 255.0, // G
                bytes[2] as f32 / 255.0, // B
                bytes[3] as f32 / 255.0, // A
            ],
        },
    }
}

/// Reason a submitted GPU batch was retained in the quarantine ledger.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum QuarantineReason {
    WaitTimeout,
    SubmitError,
    DeviceLost,
}

/// Owned Vulkan resources from one draw operation, detached so they can outlive
/// a command buffer submission if a wait times out or the device is lost.
pub struct VkDrawHandles {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    layout: vk::PipelineLayout,
    vert: vk::ShaderModule,
    frag: vk::ShaderModule,
    pipeline: vk::Pipeline,
}

unsafe impl Send for VkDrawHandles {}
unsafe impl Sync for VkDrawHandles {}

impl VkDrawHandles {
    pub unsafe fn destroy(&mut self, device: &Device) {
        if self.pipeline != vk::Pipeline::null() {
            device.destroy_pipeline(self.pipeline, None);
            self.pipeline = vk::Pipeline::null();
        }
        if self.frag != vk::ShaderModule::null() {
            device.destroy_shader_module(self.frag, None);
            self.frag = vk::ShaderModule::null();
        }
        if self.vert != vk::ShaderModule::null() {
            device.destroy_shader_module(self.vert, None);
            self.vert = vk::ShaderModule::null();
        }
        if self.layout != vk::PipelineLayout::null() {
            device.destroy_pipeline_layout(self.layout, None);
            self.layout = vk::PipelineLayout::null();
        }
        if self.pool != vk::DescriptorPool::null() {
            device.destroy_descriptor_pool(self.pool, None);
            self.pool = vk::DescriptorPool::null();
        }
        if self.set_layout != vk::DescriptorSetLayout::null() {
            device.destroy_descriptor_set_layout(self.set_layout, None);
            self.set_layout = vk::DescriptorSetLayout::null();
        }
        if self.buffer != vk::Buffer::null() {
            device.destroy_buffer(self.buffer, None);
            self.buffer = vk::Buffer::null();
        }
        if self.memory != vk::DeviceMemory::null() {
            device.free_memory(self.memory, None);
            self.memory = vk::DeviceMemory::null();
        }
    }
}

/// Closure of all GPU resources referenced by a single queue submission.
pub struct QuarantinedBatch {
    pub fence: vk::Fence,
    pub cmd: vk::CommandBuffer,
    pub command_pool: vk::CommandPool,
    pub draws: Vec<VkDrawHandles>,
    pub extra_buffers: Vec<(vk::Buffer, vk::DeviceMemory)>,
    pub extra_images: Vec<(vk::Image, vk::DeviceMemory, vk::ImageView, vk::Framebuffer)>,
    pub extra_semaphores: Vec<vk::Semaphore>,
    pub referenced_target_id: Option<u64>,
    pub bytes: u64,
    pub reason: QuarantineReason,
}

unsafe impl Send for QuarantinedBatch {}
unsafe impl Sync for QuarantinedBatch {}

impl QuarantinedBatch {
    pub fn empty_for_test(bytes: u64, reason: QuarantineReason) -> Self {
        Self {
            fence: vk::Fence::null(),
            cmd: vk::CommandBuffer::null(),
            command_pool: vk::CommandPool::null(),
            draws: Vec::new(),
            extra_buffers: Vec::new(),
            extra_images: Vec::new(),
            extra_semaphores: Vec::new(),
            referenced_target_id: None,
            bytes,
            reason,
        }
    }

    pub unsafe fn destroy(&mut self, device: &Device) {
        for draw in &mut self.draws {
            draw.destroy(device);
        }
        self.draws.clear();
        for (buffer, memory) in self.extra_buffers.drain(..) {
            if buffer != vk::Buffer::null() {
                device.destroy_buffer(buffer, None);
            }
            if memory != vk::DeviceMemory::null() {
                device.free_memory(memory, None);
            }
        }
        for (image, memory, view, fb) in self.extra_images.drain(..) {
            if fb != vk::Framebuffer::null() {
                device.destroy_framebuffer(fb, None);
            }
            if view != vk::ImageView::null() {
                device.destroy_image_view(view, None);
            }
            if image != vk::Image::null() {
                device.destroy_image(image, None);
            }
            if memory != vk::DeviceMemory::null() {
                device.free_memory(memory, None);
            }
        }
        for sem in self.extra_semaphores.drain(..) {
            if sem != vk::Semaphore::null() {
                device.destroy_semaphore(sem, None);
            }
        }
        if self.cmd != vk::CommandBuffer::null() && self.command_pool != vk::CommandPool::null() {
            device.free_command_buffers(self.command_pool, &[self.cmd]);
            self.cmd = vk::CommandBuffer::null();
        }
        if self.fence != vk::Fence::null() {
            device.destroy_fence(self.fence, None);
            self.fence = vk::Fence::null();
        }
    }
}

/// Bounded quarantine ledger for submitted GPU batches whose completion could not be verified.
#[derive(Default)]
pub struct QuarantineLedger {
    batches: Vec<QuarantinedBatch>,
    max_batches: usize,
    device_lost: bool,
    accelerated_halted: bool,
    quarantined_bytes: u64,
    retired_batches: u64,
}

impl QuarantineLedger {
    pub fn new(max_batches: usize) -> Self {
        Self {
            batches: Vec::new(),
            max_batches: max_batches.max(1),
            device_lost: false,
            accelerated_halted: false,
            quarantined_bytes: 0,
            retired_batches: 0,
        }
    }

    pub fn is_halted(&self) -> bool {
        self.accelerated_halted || self.device_lost
    }

    pub fn is_device_lost(&self) -> bool {
        self.device_lost
    }

    pub fn quarantined_count(&self) -> usize {
        self.batches.len()
    }

    pub fn quarantined_bytes(&self) -> u64 {
        self.quarantined_bytes
    }

    pub fn retired_batches(&self) -> u64 {
        self.retired_batches
    }

    pub fn has_referenced_target(&self, target_id: u64) -> bool {
        self.batches
            .iter()
            .any(|b| b.referenced_target_id == Some(target_id))
    }

    pub fn try_begin_submission(&mut self) -> Result<(), AtResult> {
        if self.device_lost || self.accelerated_halted {
            return Err(AtResult::DeviceLost);
        }
        if self.batches.len() >= self.max_batches {
            self.accelerated_halted = true;
            return Err(AtResult::DeviceLost);
        }
        Ok(())
    }

    pub fn quarantine(&mut self, batch: QuarantinedBatch) {
        if batch.reason == QuarantineReason::DeviceLost {
            self.device_lost = true;
            self.accelerated_halted = true;
        }
        self.quarantined_bytes = self.quarantined_bytes.saturating_add(batch.bytes);
        self.batches.push(batch);
        if self.batches.len() > self.max_batches {
            self.accelerated_halted = true;
        }
    }

    pub fn record_retired(&mut self) {
        self.retired_batches = self.retired_batches.saturating_add(1);
    }

    pub fn mark_device_lost(&mut self) {
        self.device_lost = true;
        self.accelerated_halted = true;
    }

    pub fn reap_with<F>(&mut self, mut check_idle: F) -> Vec<QuarantinedBatch>
    where
        F: FnMut(&QuarantinedBatch) -> Result<bool, AtResult>,
    {
        let mut reaped = Vec::new();
        let mut idx = 0;
        while idx < self.batches.len() {
            match check_idle(&self.batches[idx]) {
                Ok(true) => {
                    let batch = self.batches.swap_remove(idx);
                    self.quarantined_bytes = self.quarantined_bytes.saturating_sub(batch.bytes);
                    self.retired_batches = self.retired_batches.saturating_add(1);
                    reaped.push(batch);
                }
                Ok(false) => {
                    idx += 1;
                }
                Err(AtResult::DeviceLost) => {
                    self.device_lost = true;
                    self.accelerated_halted = true;
                    idx += 1;
                }
                Err(_) => {
                    idx += 1;
                }
            }
        }
        reaped
    }

    pub fn drain_all(&mut self) -> Vec<QuarantinedBatch> {
        self.quarantined_bytes = 0;
        std::mem::take(&mut self.batches)
    }

    pub fn attach_orphaned_target(
        &mut self,
        target_id: u64,
        image: vk::Image,
        image_memory: vk::DeviceMemory,
        image_view: vk::ImageView,
        framebuffer: vk::Framebuffer,
        host_buffer: vk::Buffer,
        host_memory: vk::DeviceMemory,
        byte_size: u64,
    ) -> bool {
        if let Some(batch) = self
            .batches
            .iter_mut()
            .rev()
            .find(|b| b.referenced_target_id == Some(target_id))
        {
            batch
                .extra_images
                .push((image, image_memory, image_view, framebuffer));
            batch.extra_buffers.push((host_buffer, host_memory));
            batch.bytes = batch.bytes.saturating_add(byte_size);
            self.quarantined_bytes = self.quarantined_bytes.saturating_add(byte_size);
            true
        } else {
            false
        }
    }
}

pub struct VulkanSubmissionState {
    pub in_flight: Vec<QuarantinedBatch>,
    pub quarantine: QuarantineLedger,
}

impl Default for VulkanSubmissionState {
    fn default() -> Self {
        Self {
            in_flight: Vec::new(),
            quarantine: QuarantineLedger::new(MAX_QUARANTINED_BATCHES),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct VulkanProbeInfo {
    pub vulkan_available: bool,
    pub device_uuid: [u8; 16],
    pub has_ext_memory_fd: bool,
    pub has_ext_semaphore_fd: bool,
    pub has_ext_memory_fd_entrypoints: bool,
    pub has_ext_semaphore_fd_entrypoints: bool,
    pub has_get_physical_device_properties2: bool,
    pub has_dedicated_allocation: bool,
    pub has_bidirectional_binary_semaphore: bool,
    pub requires_dedicated_allocation: bool,
    pub format_supported: bool,
    pub gl_internal_format: u32,
    pub image_tiling: u32,
    pub image_usage_flags: u32,
    pub device_local_budget_bytes: u64,
    pub host_staging_budget_bytes: u64,
    pub device_lost: bool,
    pub accelerated_halted: bool,
    pub has_ext_memory_dma_buf: bool,
    pub has_ext_image_drm_format_modifier: bool,
    pub has_dmabuf_entrypoints: bool,
    pub dmabuf_supported: bool,
    pub has_sync_fd_semaphore: bool,
}

fn write_reject_detail(buf: &mut [std::ffi::c_char; 128], msg: &str) {
    buf.fill(0);
    let bytes = msg.as_bytes();
    let len = bytes.len().min(buf.len() - 1);
    for (dst, &src) in buf[..len].iter_mut().zip(&bytes[..len]) {
        *dst = src as std::ffi::c_char;
    }
}

/// Discover single-plane exportable DRM format modifiers usable as a DMA-BUF
/// color attachment on `physical_device` for `format`, preferring `DRM_FORMAT_MOD_LINEAR`.
pub fn discover_exportable_dmabuf_modifiers(
    instance: &Instance,
    physical_device: vk::PhysicalDevice,
    format: vk::Format,
) -> Vec<u64> {
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
        | vk::ImageUsageFlags::TRANSFER_SRC
        | vk::ImageUsageFlags::SAMPLED;

    let mut drm_props_list = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut fmt_props2 = vk::FormatProperties2::default();
    fmt_props2.p_next = &mut drm_props_list as *mut _ as *mut std::ffi::c_void;
    unsafe {
        instance.get_physical_device_format_properties2(physical_device, format, &mut fmt_props2);
    }

    let count = drm_props_list.drm_format_modifier_count as usize;
    if count == 0 {
        return Vec::new();
    }
    let mut modifiers = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut drm_props_list2 = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut modifiers);
    let mut fmt_props2b = vk::FormatProperties2::default();
    fmt_props2b.p_next = &mut drm_props_list2 as *mut _ as *mut std::ffi::c_void;
    unsafe {
        instance.get_physical_device_format_properties2(physical_device, format, &mut fmt_props2b);
    }

    let mut supported = Vec::new();
    for m in modifiers {
        if m.drm_format_modifier == DRM_FORMAT_MOD_INVALID
            || m.drm_format_modifier_plane_count != 1
            || !m
                .drm_format_modifier_tiling_features
                .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT)
        {
            continue;
        }
        let ext_img_fmt_info = vk::PhysicalDeviceExternalImageFormatInfo::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut drm_modifier_info = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(m.drm_format_modifier);
        drm_modifier_info.p_next = &ext_img_fmt_info as *const _ as *const std::ffi::c_void;
        let mut img_fmt_info2 = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(usage)
            .flags(vk::ImageCreateFlags::empty());
        img_fmt_info2.p_next = &drm_modifier_info as *const _ as *const std::ffi::c_void;

        let mut ext_img_props = vk::ExternalImageFormatProperties::default();
        let mut img_fmt_props2 =
            vk::ImageFormatProperties2::default().push_next(&mut ext_img_props);
        let res = unsafe {
            instance.get_physical_device_image_format_properties2(
                physical_device,
                &img_fmt_info2,
                &mut img_fmt_props2,
            )
        };
        let extent = img_fmt_props2.image_format_properties.max_extent;
        if res.is_ok()
            && extent.width > 0
            && extent.height > 0
            && ext_img_props
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
        {
            if m.drm_format_modifier == DRM_FORMAT_MOD_LINEAR {
                supported.insert(0, m.drm_format_modifier);
            } else {
                supported.push(m.drm_format_modifier);
            }
        }
    }
    supported
}

/// Partition discovered modifiers into an ordered list of candidate modifier sets
/// to try during image creation: `DRM_FORMAT_MOD_LINEAR` alone first (for universal
/// multi-GPU / GDK compatibility), followed by any remaining exportable modifiers.
pub fn order_dmabuf_modifier_candidates(modifiers: &[u64]) -> Vec<Vec<u64>> {
    let mut batches = Vec::new();
    let mut fallback = Vec::new();
    let mut has_linear = false;
    for &m in modifiers {
        if m == DRM_FORMAT_MOD_INVALID {
            continue;
        }
        if m == DRM_FORMAT_MOD_LINEAR {
            has_linear = true;
        } else if !fallback.contains(&m) {
            fallback.push(m);
        }
    }
    if has_linear {
        batches.push(vec![DRM_FORMAT_MOD_LINEAR]);
    }
    if !fallback.is_empty() {
        batches.push(fallback);
    }
    batches
}

/// Map pixel format to DRM fourcc for single-plane DMA-BUF export.
pub fn pixel_format_to_drm_fourcc(format: AtPixelFormat) -> Result<u32, AtResult> {
    match format {
        AtPixelFormat::Rgba8 => Ok(DRM_FORMAT_ABGR8888),
        AtPixelFormat::Bgra8 => Ok(DRM_FORMAT_ARGB8888),
        _ => Err(AtResult::Unsupported),
    }
}

/// Probe whether a physical device can export a DRM-format-modifier image
/// as a DMA-BUF fd usable as a color attachment.
fn probe_dmabuf_support(
    instance: &Instance,
    physical_device: vk::PhysicalDevice,
    format: vk::Format,
) -> bool {
    !discover_exportable_dmabuf_modifiers(instance, physical_device, format).is_empty()
}


/// Evaluate Vulkan + GL probe inputs and route policy into a deterministic capability report.
pub fn evaluate_capabilities(
    probe: &VulkanProbeInfo,
    policy: &AtRoutePolicy,
    gl_probe: Option<&AtGlContextProbe>,
) -> AtRendererCapabilities {
    let mut caps = AtRendererCapabilities {
        vulkan_available: u32::from(probe.vulkan_available),
        opaque_fd_gl_supported: 0,
        dmabuf_supported: u32::from(probe.dmabuf_supported),
        memory_fallback_supported: 1,
        has_ext_memory_fd: u32::from(probe.has_ext_memory_fd),
        has_ext_semaphore_fd: u32::from(probe.has_ext_semaphore_fd),
        has_get_physical_device_properties2: u32::from(probe.has_get_physical_device_properties2),
        has_dedicated_allocation: u32::from(probe.has_dedicated_allocation),
        has_bidirectional_binary_semaphore: u32::from(probe.has_bidirectional_binary_semaphore),
        requires_dedicated_allocation: u32::from(probe.requires_dedicated_allocation),
        format_supported: u32::from(probe.format_supported),
        gl_internal_format: probe.gl_internal_format,
        image_tiling: probe.image_tiling,
        image_usage_flags: probe.image_usage_flags,
        reject_reason: AtCapabilityRejectReason::None as u32,
        selected_content_backend: AtContentBackend::Auto as u32,
        selected_transport: AtTransportKind::Memory as u32,
        selected_gtk_renderer: AtGtkRendererKind::Auto as u32,
        gl_uuid_matched: 0,
        max_surface_slots: AT_DEFAULT_MAX_BUFFER_POOL,
        max_open_fds: MAX_OPEN_FDS,
        max_quarantined_batches: MAX_QUARANTINED_BATCHES as u32,
        device_local_budget_bytes: probe.device_local_budget_bytes,
        host_staging_budget_bytes: probe.host_staging_budget_bytes,
        vulkan_device_uuid: probe.device_uuid,
        ..AtRendererCapabilities::default()
    };

    if probe.vulkan_available && probe.device_uuid != [0u8; 16] {
        if let Some(gl) = gl_probe {
            let count = (gl.num_device_uuids as usize).min(gl.device_uuids.len());
            if gl.device_uuids[..count]
                .iter()
                .any(|uuid| *uuid == probe.device_uuid)
            {
                caps.gl_uuid_matched = 1;
            }
        }
    }

    let forces_opengl = policy.mode == AtRouteMode::OpenGl as u32
        || policy.content_backend == AtContentBackend::OpenGl as u32;
    let policy_disallows = forces_opengl
        || policy.preferred_transport == AtTransportKind::Memory as u32
        || policy.gtk_renderer == AtGtkRendererKind::Cairo as u32;

    let preferred = policy.preferred_transport;
    let wants_opaque = preferred == AtTransportKind::Auto as u32
        || preferred == AtTransportKind::OpaqueFdGl as u32;

    // A transport-specific capability is only selectable when the device is healthy.
    let dmabuf_selectable =
        probe.dmabuf_supported && !probe.device_lost && !probe.accelerated_halted;

    if policy_disallows {
        caps.reject_reason = AtCapabilityRejectReason::PolicyDisallowed as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "route policy disallows Vulkan opaque-FD GL transport",
        );
    } else if !probe.vulkan_available {
        caps.reject_reason = AtCapabilityRejectReason::VulkanUnavailable as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "Vulkan 1.3 loader or physical device unavailable",
        );
    } else if probe.device_lost {
        caps.reject_reason = AtCapabilityRejectReason::DeviceLost as u32;
        write_reject_detail(&mut caps.reject_detail, "Vulkan device is lost");
    } else if probe.accelerated_halted {
        caps.reject_reason = AtCapabilityRejectReason::QuarantineHalted as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "accelerated route halted after quarantine limit exceeded",
        );
    } else if wants_opaque
        && (!probe.has_get_physical_device_properties2
            || !probe.has_ext_memory_fd
            || !probe.has_ext_semaphore_fd)
    {
        caps.reject_reason = AtCapabilityRejectReason::MissingExtension as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "required Vulkan external memory/semaphore FD extension missing",
        );
    } else if wants_opaque
        && (!probe.has_ext_memory_fd_entrypoints || !probe.has_ext_semaphore_fd_entrypoints)
    {
        caps.reject_reason = AtCapabilityRejectReason::MissingEntrypoint as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "required Vulkan external FD device entrypoint missing",
        );
    } else if wants_opaque && !probe.format_supported {
        caps.reject_reason = AtCapabilityRejectReason::UnsupportedFormatUsage as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "external opaque-FD format/usage unsupported",
        );
    } else if wants_opaque
        && probe.image_tiling != AtImageTiling::Optimal as u32
        && probe.image_tiling != AtImageTiling::Linear as u32
    {
        caps.reject_reason = AtCapabilityRejectReason::UnsupportedTiling as u32;
        write_reject_detail(&mut caps.reject_detail, "unsupported image tiling");
    } else if wants_opaque
        && probe.requires_dedicated_allocation
        && !probe.has_dedicated_allocation
    {
        caps.reject_reason = AtCapabilityRejectReason::DedicatedConstraint as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "dedicated allocation required but VK_KHR_dedicated_allocation unavailable",
        );
    } else if wants_opaque && !probe.has_bidirectional_binary_semaphore {
        caps.reject_reason = AtCapabilityRejectReason::SemaphoreUnsupported as u32;
        write_reject_detail(
            &mut caps.reject_detail,
            "bidirectional opaque-FD binary semaphore unsupported",
        );
    } else if wants_opaque {
        match gl_probe {
            None => {
                caps.reject_reason = AtCapabilityRejectReason::UnverifiableIdentity as u32;
                write_reject_detail(
                    &mut caps.reject_detail,
                    "GL context probe absent; device UUID and GL extensions unverified",
                );
            }
            Some(gl)
                if gl.has_gl_ext_memory_object_fd == 0 || gl.has_gl_ext_semaphore_fd == 0 =>
            {
                caps.reject_reason = AtCapabilityRejectReason::GlExtensionMissing as u32;
                write_reject_detail(
                    &mut caps.reject_detail,
                    "GL_EXT_memory_object_fd or GL_EXT_semaphore_fd missing",
                );
            }
            Some(gl) if probe.device_uuid == [0u8; 16] || gl.num_device_uuids == 0 => {
                caps.reject_reason = AtCapabilityRejectReason::UnverifiableIdentity as u32;
                write_reject_detail(
                    &mut caps.reject_detail,
                    "Vulkan or GL device UUID unavailable",
                );
            }
            Some(_) if caps.gl_uuid_matched == 0 => {
                caps.reject_reason = AtCapabilityRejectReason::UuidMismatch as u32;
                write_reject_detail(
                    &mut caps.reject_detail,
                    "GL context device UUID does not match Vulkan physical device UUID",
                );
            }
            Some(_) => {
                caps.opaque_fd_gl_supported = 1;
                caps.reject_reason = AtCapabilityRejectReason::None as u32;
            }
        }
    }

    // An explicitly requested DMA-BUF route that is unavailable must report why,
    // while still falling back to Memory for the actual selected transport.
    if preferred == AtTransportKind::Dmabuf as u32
        && caps.reject_reason == AtCapabilityRejectReason::None as u32
        && !dmabuf_selectable
    {
        let missing_extension = !probe.has_ext_memory_dma_buf
            || !probe.has_ext_image_drm_format_modifier
            || !probe.has_ext_memory_fd
            || !probe.has_ext_semaphore_fd;
        if missing_extension {
            caps.reject_reason = AtCapabilityRejectReason::MissingExtension as u32;
            write_reject_detail(
                &mut caps.reject_detail,
                "VK_EXT_external_memory_dma_buf or DRM format modifier extension missing",
            );
        } else if !probe.has_dmabuf_entrypoints {
            caps.reject_reason = AtCapabilityRejectReason::MissingEntrypoint as u32;
            write_reject_detail(
                &mut caps.reject_detail,
                "required DMA-BUF DRM format modifier entrypoint missing",
            );
        } else {
            caps.reject_reason = AtCapabilityRejectReason::UnsupportedFormatUsage as u32;
            write_reject_detail(
                &mut caps.reject_detail,
                "DMA-BUF DRM-format-modifier image format/usage unsupported",
            );
        }
    }

    let vulkan_healthy =
        probe.vulkan_available && !probe.device_lost && !probe.accelerated_halted;
    let fallback_content_backend = if vulkan_healthy {
        AtContentBackend::Vulkan as u32
    } else if policy.strict_no_backend_fallback == 0 {
        AtContentBackend::OpenGl as u32
    } else {
        AtContentBackend::Vulkan as u32
    };

    if forces_opengl {
        caps.selected_content_backend = AtContentBackend::OpenGl as u32;
        caps.selected_transport = AtTransportKind::Memory as u32;
        caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
            policy.gtk_renderer
        } else {
            AtGtkRendererKind::Gl as u32
        };
    } else if preferred == AtTransportKind::Dmabuf as u32 {
        caps.selected_content_backend = fallback_content_backend;
        caps.selected_transport = if dmabuf_selectable {
            AtTransportKind::Dmabuf as u32
        } else {
            AtTransportKind::Memory as u32
        };
        caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
            policy.gtk_renderer
        } else if dmabuf_selectable {
            AtGtkRendererKind::Vulkan as u32
        } else {
            AtGtkRendererKind::Gl as u32
        };
    } else if preferred == AtTransportKind::OpaqueFdGl as u32 {
        caps.selected_content_backend = fallback_content_backend;
        if caps.opaque_fd_gl_supported == 1 {
            caps.selected_transport = AtTransportKind::OpaqueFdGl as u32;
            caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
                policy.gtk_renderer
            } else {
                AtGtkRendererKind::Ngl as u32
            };
        } else if gl_probe.is_some()
            && !policy_disallows
            && dmabuf_selectable
            && policy.strict_no_transport_fallback == 0
        {
            // Opaque-FD was preferred and a GL probe is present, but the GL
            // consumer cannot import it (e.g. GL_EXT_semaphore_fd or a
            // device-UUID match missing); fall forward to DMA-BUF, which keeps
            // the same zero-copy Vulkan content, before dropping to memory.
            // Without a GL probe the consumer identity is unverified and the
            // route stays conservative (memory). The negotiated route is
            // ACCEPTED, so any rejection detail about the abandoned opaque-FD
            // preference is cleared.
            caps.selected_content_backend = AtContentBackend::Vulkan as u32;
            caps.selected_transport = AtTransportKind::Dmabuf as u32;
            caps.reject_reason = AtCapabilityRejectReason::None as u32;
            caps.reject_detail.fill(0);
            caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
                policy.gtk_renderer
            } else {
                AtGtkRendererKind::Vulkan as u32
            };
        } else {
            caps.selected_transport = AtTransportKind::Memory as u32;
            caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
                policy.gtk_renderer
            } else {
                AtGtkRendererKind::Gl as u32
            };
        }
    } else if !policy_disallows && dmabuf_selectable {
        // Auto route prefers DMA-BUF when available.
        caps.selected_content_backend = AtContentBackend::Vulkan as u32;
        caps.selected_transport = AtTransportKind::Dmabuf as u32;
        caps.reject_reason = AtCapabilityRejectReason::None as u32;
        caps.reject_detail.fill(0);
        caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
            policy.gtk_renderer
        } else {
            AtGtkRendererKind::Vulkan as u32
        };
    } else if !policy_disallows && caps.opaque_fd_gl_supported == 1 {
        caps.selected_content_backend = AtContentBackend::Vulkan as u32;
        caps.selected_transport = AtTransportKind::OpaqueFdGl as u32;
        caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
            policy.gtk_renderer
        } else {
            AtGtkRendererKind::Ngl as u32
        };
    } else {
        caps.selected_content_backend = fallback_content_backend;
        caps.selected_transport = AtTransportKind::Memory as u32;
        caps.selected_gtk_renderer = if policy.gtk_renderer != AtGtkRendererKind::Auto as u32 {
            policy.gtk_renderer
        } else {
            AtGtkRendererKind::Gl as u32
        };
    }

    caps
}

pub fn probe_capabilities_without_vulkan(
    policy: &AtRoutePolicy,
    gl_probe: Option<&AtGlContextProbe>,
) -> AtRendererCapabilities {
    evaluate_capabilities(&VulkanProbeInfo::default(), policy, gl_probe)
}

#[derive(Copy, Clone, Debug, Default)]
pub struct VulkanStatsSnapshot {
    pub quarantined_batches: u32,
    pub device_lost: bool,
    pub accelerated_halted: bool,
    pub device_bytes_allocated: u64,
    pub host_bytes_allocated: u64,
    pub quarantined_bytes: u64,
    pub diagnostic_readback_bytes: u64,
    pub gpu_copy_bytes: u64,
    pub retired_batches: u64,
}

/// Low-level Vulkan context holding instance, physical device, device, queue, and pool.
pub struct VulkanContext {
    pub entry: Entry,
    pub instance: Instance,
    pub physical_device: vk::PhysicalDevice,
    pub device: Device,
    pub queue: vk::Queue,
    pub queue_family_index: u32,
    pub device_name: String,
    pub device_uuid: [u8; 16],
    pub memory_properties: vk::PhysicalDeviceMemoryProperties,
    pub command_pool: vk::CommandPool,
    pub has_ext_memory_fd: bool,
    pub has_ext_semaphore_fd: bool,
    pub has_get_physical_device_properties2: bool,
    pub has_dedicated_allocation: bool,
    pub ext_memory_fd: Option<ash::khr::external_memory_fd::Device>,
    pub ext_semaphore_fd: Option<ash::khr::external_semaphore_fd::Device>,
    pub has_bidirectional_binary_semaphore: bool,
    pub external_image_format_supported: bool,
    pub requires_dedicated_allocation: bool,
    pub has_ext_memory_dma_buf: bool,
    pub has_ext_image_drm_format_modifier: bool,
    pub ext_image_drm_format_modifier: Option<ash::ext::image_drm_format_modifier::Device>,
    pub dmabuf_supported: bool,
    pub has_sync_fd_semaphore: bool,
    pub device_local_budget_bytes: u64,
    pub host_staging_budget_bytes: u64,
    pub submission_state: Mutex<VulkanSubmissionState>,
    pub next_target_id: AtomicU64,
    pub fence_wait_timeout_ns: u64,
    pub diagnostic_readback_bytes: AtomicU64,
    pub gpu_copy_bytes: AtomicU64,
    pub device_bytes_allocated: AtomicU64,
    pub host_bytes_allocated: AtomicU64,
    pub force_device_lost_flag: AtomicBool,
}

unsafe impl Send for VulkanContext {}
unsafe impl Sync for VulkanContext {}

impl VulkanContext {
    /// Initialize Vulkan loader, instance, and pick the best physical device.
    pub fn new(preferred_device: Option<&str>) -> Result<Self, AtResult> {
        let entry = unsafe { Entry::load() }.map_err(|_| AtResult::Unsupported)?;
        let loader_version = unsafe { entry.try_enumerate_instance_version() }
            .map_err(|_| AtResult::Unsupported)?
            .unwrap_or(vk::API_VERSION_1_0);
        if loader_version < vk::API_VERSION_1_3 {
            return Err(AtResult::Unsupported);
        }

        let app_name = b"ARXANT Renderer\0";
        let engine_name = b"ARXANT D2\0";
        let app_info = vk::ApplicationInfo::default()
            .application_name(unsafe { CStr::from_bytes_with_nul_unchecked(app_name) })
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_name(unsafe { CStr::from_bytes_with_nul_unchecked(engine_name) })
            .engine_version(vk::make_api_version(0, 0, 1, 0))
            .api_version(vk::API_VERSION_1_3);

        let avail_inst_exts = unsafe { entry.enumerate_instance_extension_properties(None) }
            .unwrap_or_default();
        let has_inst_ext = |name: &CStr| {
            avail_inst_exts
                .iter()
                .any(|ext| unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) } == name)
        };
        let mut enabled_inst_exts = Vec::new();
        let has_props2_ext = has_inst_ext(vk::KHR_GET_PHYSICAL_DEVICE_PROPERTIES2_NAME);
        if has_props2_ext {
            enabled_inst_exts.push(vk::KHR_GET_PHYSICAL_DEVICE_PROPERTIES2_NAME.as_ptr());
        }
        if has_inst_ext(vk::KHR_EXTERNAL_MEMORY_CAPABILITIES_NAME) {
            enabled_inst_exts.push(vk::KHR_EXTERNAL_MEMORY_CAPABILITIES_NAME.as_ptr());
        }
        if has_inst_ext(vk::KHR_EXTERNAL_SEMAPHORE_CAPABILITIES_NAME) {
            enabled_inst_exts.push(vk::KHR_EXTERNAL_SEMAPHORE_CAPABILITIES_NAME.as_ptr());
        }
        let has_get_physical_device_properties2 =
            has_props2_ext || loader_version >= vk::API_VERSION_1_1;

        let instance_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&enabled_inst_exts);

        let instance = unsafe { entry.create_instance(&instance_info, None) }
            .map_err(|_| AtResult::Unsupported)?;

        let physical_devices = match unsafe { instance.enumerate_physical_devices() } {
            Ok(devs) if !devs.is_empty() => devs,
            _ => {
                unsafe {
                    instance.destroy_instance(None);
                }
                return Err(AtResult::Unsupported);
            }
        };

        let mut best_device: Option<(vk::PhysicalDevice, u32, String, i32)> = None;

        for device in physical_devices {
            let props = unsafe { instance.get_physical_device_properties(device) };
            if props.api_version < vk::API_VERSION_1_3 {
                continue;
            }
            let qf_props = unsafe { instance.get_physical_device_queue_family_properties(device) };

            let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();

            let graphics_qf = qf_props.iter().enumerate().find_map(|(idx, qf)| {
                if qf.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
                    Some(idx as u32)
                } else {
                    None
                }
            });

            let qf_index = match graphics_qf {
                Some(qf) => qf,
                None => continue,
            };

            // Verify color attachment format support for optimal tiling
            let rgba_props = unsafe {
                instance.get_physical_device_format_properties(device, vk::Format::R8G8B8A8_UNORM)
            };
            if !rgba_props
                .optimal_tiling_features
                .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT)
            {
                continue;
            }

            let mut score = match props.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 1000,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 500,
                vk::PhysicalDeviceType::VIRTUAL_GPU => 100,
                vk::PhysicalDeviceType::CPU => 10,
                _ => 1,
            };

            if let Some(pref) = preferred_device {
                if name.to_lowercase().contains(&pref.to_lowercase()) {
                    score += 10000;
                }
            }

            if best_device.as_ref().is_none_or(|(_, _, _, s)| score > *s) {
                best_device = Some((device, qf_index, name, score));
            }
        }

        let (physical_device, queue_family_index, device_name, _) = match best_device {
            Some(dev) => dev,
            None => {
                unsafe {
                    instance.destroy_instance(None);
                }
                return Err(AtResult::Unsupported);
            }
        };

        let avail_dev_exts = unsafe { instance.enumerate_device_extension_properties(physical_device) }
            .unwrap_or_default();
        let has_dev_ext = |name: &CStr| {
            avail_dev_exts
                .iter()
                .any(|ext| unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) } == name)
        };
        let has_ext_memory_fd = has_dev_ext(vk::KHR_EXTERNAL_MEMORY_FD_NAME);
        let has_ext_semaphore_fd = has_dev_ext(vk::KHR_EXTERNAL_SEMAPHORE_FD_NAME);
        let has_dedicated_ext = has_dev_ext(vk::KHR_DEDICATED_ALLOCATION_NAME);
        let has_ext_memory_dma_buf = has_dev_ext(vk::EXT_EXTERNAL_MEMORY_DMA_BUF_NAME);
        let has_ext_image_drm_format_modifier = has_dev_ext(vk::EXT_IMAGE_DRM_FORMAT_MODIFIER_NAME);

        let mut enabled_dev_exts = Vec::new();
        if has_dev_ext(vk::KHR_EXTERNAL_MEMORY_NAME) {
            enabled_dev_exts.push(vk::KHR_EXTERNAL_MEMORY_NAME.as_ptr());
        }
        if has_ext_memory_fd {
            enabled_dev_exts.push(vk::KHR_EXTERNAL_MEMORY_FD_NAME.as_ptr());
        }
        if has_dev_ext(vk::KHR_EXTERNAL_SEMAPHORE_NAME) {
            enabled_dev_exts.push(vk::KHR_EXTERNAL_SEMAPHORE_NAME.as_ptr());
        }
        if has_ext_semaphore_fd {
            enabled_dev_exts.push(vk::KHR_EXTERNAL_SEMAPHORE_FD_NAME.as_ptr());
        }
        if has_dev_ext(vk::KHR_GET_MEMORY_REQUIREMENTS2_NAME) {
            enabled_dev_exts.push(vk::KHR_GET_MEMORY_REQUIREMENTS2_NAME.as_ptr());
        }
        if has_dedicated_ext {
            enabled_dev_exts.push(vk::KHR_DEDICATED_ALLOCATION_NAME.as_ptr());
        }
        if has_ext_memory_dma_buf {
            enabled_dev_exts.push(vk::EXT_EXTERNAL_MEMORY_DMA_BUF_NAME.as_ptr());
        }
        if has_ext_image_drm_format_modifier {
            enabled_dev_exts.push(vk::EXT_IMAGE_DRM_FORMAT_MODIFIER_NAME.as_ptr());
        }

        let dev_props = unsafe { instance.get_physical_device_properties(physical_device) };
        let has_dedicated_allocation =
            has_dedicated_ext || dev_props.api_version >= vk::API_VERSION_1_1;

        let mut id_props = vk::PhysicalDeviceIDProperties::default();
        let mut props2 = vk::PhysicalDeviceProperties2::default().push_next(&mut id_props);
        unsafe { instance.get_physical_device_properties2(physical_device, &mut props2) };
        let device_uuid = id_props.device_uuid;

        let queue_priorities = [1.0f32];
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family_index)
            .queue_priorities(&queue_priorities);

        let queue_infos = [queue_info];
        let device_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_infos)
            .enabled_extension_names(&enabled_dev_exts);

        let device = match unsafe { instance.create_device(physical_device, &device_info, None) } {
            Ok(d) => d,
            Err(_) => {
                unsafe {
                    instance.destroy_instance(None);
                }
                return Err(AtResult::DeviceLost);
            }
        };

        let queue = unsafe { device.get_device_queue(queue_family_index, 0) };

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(queue_family_index)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);

        let command_pool = match unsafe { device.create_command_pool(&pool_info, None) } {
            Ok(cp) => cp,
            Err(_) => {
                unsafe {
                    device.destroy_device(None);
                    instance.destroy_instance(None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let memory_properties =
            unsafe { instance.get_physical_device_memory_properties(physical_device) };

        let mut device_local_budget_bytes = 0u64;
        let mut host_staging_budget_bytes = 0u64;
        for i in 0..memory_properties.memory_heap_count as usize {
            let heap = memory_properties.memory_heaps[i];
            if heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
                device_local_budget_bytes = device_local_budget_bytes.saturating_add(heap.size);
            } else {
                host_staging_budget_bytes = host_staging_budget_bytes.saturating_add(heap.size);
            }
        }
        if host_staging_budget_bytes == 0 {
            host_staging_budget_bytes = device_local_budget_bytes;
        }

        let ext_memory_fd = if has_ext_memory_fd {
            Some(ash::khr::external_memory_fd::Device::new(&instance, &device))
        } else {
            None
        };
        let ext_semaphore_fd = if has_ext_semaphore_fd {
            Some(ash::khr::external_semaphore_fd::Device::new(
                &instance, &device,
            ))
        } else {
            None
        };
        let ext_image_drm_format_modifier = if has_ext_image_drm_format_modifier {
            Some(ash::ext::image_drm_format_modifier::Device::new(
                &instance, &device,
            ))
        } else {
            None
        };

        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::SAMPLED;
        let mut ext_img_fmt_info = vk::PhysicalDeviceExternalImageFormatInfo::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let img_fmt_info2 = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(vk::Format::R8G8B8A8_UNORM)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .flags(vk::ImageCreateFlags::empty())
            .push_next(&mut ext_img_fmt_info);
        let mut ext_img_props = vk::ExternalImageFormatProperties::default();
        let mut img_fmt_props2 =
            vk::ImageFormatProperties2::default().push_next(&mut ext_img_props);
        let ext_img_res = unsafe {
            instance.get_physical_device_image_format_properties2(
                physical_device,
                &img_fmt_info2,
                &mut img_fmt_props2,
            )
        };
        let (external_image_format_supported, requires_dedicated_allocation) = match ext_img_res {
            Ok(()) => {
                let feats = ext_img_props
                    .external_memory_properties
                    .external_memory_features;
                let exportable = feats.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE);
                let dedicated_only =
                    feats.contains(vk::ExternalMemoryFeatureFlags::DEDICATED_ONLY);
                (exportable, dedicated_only)
            }
            Err(_) => (false, false),
        };

        let sem_info = vk::PhysicalDeviceExternalSemaphoreInfo::default()
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let mut sem_props = vk::ExternalSemaphoreProperties::default();
        unsafe {
            instance.get_physical_device_external_semaphore_properties(
                physical_device,
                &sem_info,
                &mut sem_props,
            );
        }
        let has_bidirectional_binary_semaphore = has_ext_semaphore_fd
            && sem_props.external_semaphore_features.contains(
                vk::ExternalSemaphoreFeatureFlags::EXPORTABLE
                    | vk::ExternalSemaphoreFeatureFlags::IMPORTABLE,
            );

        let sync_fd_sem_info = vk::PhysicalDeviceExternalSemaphoreInfo::default()
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        let mut sync_fd_sem_props = vk::ExternalSemaphoreProperties::default();
        unsafe {
            instance.get_physical_device_external_semaphore_properties(
                physical_device,
                &sync_fd_sem_info,
                &mut sync_fd_sem_props,
            );
        }
        let has_sync_fd_semaphore = has_ext_semaphore_fd
            && sync_fd_sem_props.external_semaphore_features.contains(
                vk::ExternalSemaphoreFeatureFlags::EXPORTABLE
                    | vk::ExternalSemaphoreFeatureFlags::IMPORTABLE,
            );

        let dmabuf_supported = has_ext_memory_dma_buf
            && has_ext_image_drm_format_modifier
            && has_ext_memory_fd
            && has_ext_semaphore_fd
            && probe_dmabuf_support(&instance, physical_device, vk::Format::R8G8B8A8_UNORM);

        Ok(Self {
            entry,
            instance,
            physical_device,
            device,
            queue,
            queue_family_index,
            device_name,
            device_uuid,
            memory_properties,
            command_pool,
            has_ext_memory_fd,
            has_ext_semaphore_fd,
            has_get_physical_device_properties2,
            has_dedicated_allocation,
            ext_memory_fd,
            ext_semaphore_fd,
            has_bidirectional_binary_semaphore,
            external_image_format_supported,
            requires_dedicated_allocation,
            has_ext_memory_dma_buf,
            has_ext_image_drm_format_modifier,
            ext_image_drm_format_modifier,
            dmabuf_supported,
            has_sync_fd_semaphore,
            device_local_budget_bytes,
            host_staging_budget_bytes,
            submission_state: Mutex::new(VulkanSubmissionState::default()),
            next_target_id: AtomicU64::new(1),
            fence_wait_timeout_ns: DEFAULT_FENCE_WAIT_TIMEOUT_NS,
            diagnostic_readback_bytes: AtomicU64::new(0),
            gpu_copy_bytes: AtomicU64::new(0),
            device_bytes_allocated: AtomicU64::new(0),
            host_bytes_allocated: AtomicU64::new(0),
            force_device_lost_flag: AtomicBool::new(false),
        })
    }

    pub fn reap_submissions(&self) {
        let mut to_destroy = Vec::new();
        {
            let mut state = self
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let device_lost = state.quarantine.is_device_lost();
            let mut idx = 0;
            while idx < state.in_flight.len() {
                let fence = state.in_flight[idx].fence;
                let status = if fence == vk::Fence::null() {
                    Ok(true)
                } else if device_lost {
                    Err(vk::Result::ERROR_DEVICE_LOST)
                } else {
                    unsafe { self.device.get_fence_status(fence) }
                };
                match status {
                    Ok(true) => {
                        let batch = state.in_flight.swap_remove(idx);
                        state.quarantine.record_retired();
                        to_destroy.push(batch);
                    }
                    Ok(false) => {
                        idx += 1;
                    }
                    Err(vk::Result::ERROR_DEVICE_LOST) => {
                        let mut batch = state.in_flight.swap_remove(idx);
                        batch.reason = QuarantineReason::DeviceLost;
                        state.quarantine.quarantine(batch);
                    }
                    Err(_) => {
                        idx += 1;
                    }
                }
            }
            if !state.quarantine.is_device_lost() {
                let reaped = state.quarantine.reap_with(|batch| {
                    if batch.fence == vk::Fence::null() {
                        return Ok(true);
                    }
                    match unsafe { self.device.get_fence_status(batch.fence) } {
                        Ok(done) => Ok(done),
                        Err(vk::Result::ERROR_DEVICE_LOST) => Err(AtResult::DeviceLost),
                        Err(_) => Ok(false),
                    }
                });
                to_destroy.extend(reaped);
            }
        }
        for mut batch in to_destroy {
            unsafe { batch.destroy(&self.device) };
        }
    }

    pub fn is_accelerated_halted(&self) -> bool {
        if self.force_device_lost_flag.load(Ordering::Acquire) {
            return true;
        }
        let state = self
            .submission_state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.quarantine.is_halted()
    }

    /// NVIDIA Vulkan on the Linux proprietary stack shares `libnvidia-glcore`
    /// with the GL/EGL driver. Destroying Vulkan objects (notably readback
    /// fences) while an NVIDIA EGL context is alive in the same process can
    /// crash inside glcore; surfaces that only need the CPU/memory transport
    /// are therefore composed on the host instead of on such a device.
    pub fn is_nvidia_device(&self) -> bool {
        let name = self.device_name.to_lowercase();
        name.contains("nvidia") || name.contains("geforce") || name.contains("quadro")
    }

    pub fn stats_snapshot(&self) -> VulkanStatsSnapshot {
        self.reap_submissions();
        let state = self
            .submission_state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let force_lost = self.force_device_lost_flag.load(Ordering::Acquire);
        VulkanStatsSnapshot {
            quarantined_batches: state.quarantine.quarantined_count() as u32,
            device_lost: state.quarantine.is_device_lost() || force_lost,
            accelerated_halted: state.quarantine.is_halted() || force_lost,
            device_bytes_allocated: self.device_bytes_allocated.load(Ordering::Acquire),
            host_bytes_allocated: self.host_bytes_allocated.load(Ordering::Acquire),
            quarantined_bytes: state.quarantine.quarantined_bytes(),
            diagnostic_readback_bytes: self.diagnostic_readback_bytes.load(Ordering::Acquire),
            gpu_copy_bytes: self.gpu_copy_bytes.load(Ordering::Acquire),
            retired_batches: state.quarantine.retired_batches(),
        }
    }

    pub fn probe_capabilities(
        &self,
        policy: &AtRoutePolicy,
        gl_probe: Option<&AtGlContextProbe>,
    ) -> AtRendererCapabilities {
        let stats = self.stats_snapshot();
        let probe = VulkanProbeInfo {
            vulkan_available: true,
            device_uuid: self.device_uuid,
            has_ext_memory_fd: self.has_ext_memory_fd,
            has_ext_semaphore_fd: self.has_ext_semaphore_fd,
            has_ext_memory_fd_entrypoints: self.ext_memory_fd.is_some(),
            has_ext_semaphore_fd_entrypoints: self.ext_semaphore_fd.is_some(),
            has_get_physical_device_properties2: self.has_get_physical_device_properties2,
            has_dedicated_allocation: self.has_dedicated_allocation,
            has_bidirectional_binary_semaphore: self.has_bidirectional_binary_semaphore,
            requires_dedicated_allocation: self.requires_dedicated_allocation,
            format_supported: self.external_image_format_supported,
            gl_internal_format: AT_GL_RGBA8,
            image_tiling: AtImageTiling::Optimal as u32,
            image_usage_flags: (vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED)
                .as_raw(),
            device_local_budget_bytes: self.device_local_budget_bytes,
            host_staging_budget_bytes: self.host_staging_budget_bytes,
            device_lost: stats.device_lost,
            accelerated_halted: stats.accelerated_halted,
            has_ext_memory_dma_buf: self.has_ext_memory_dma_buf,
            has_ext_image_drm_format_modifier: self.has_ext_image_drm_format_modifier,
            has_dmabuf_entrypoints: self.ext_memory_fd.is_some()
                && self.ext_image_drm_format_modifier.is_some(),
            dmabuf_supported: self.dmabuf_supported,
            has_sync_fd_semaphore: self.has_sync_fd_semaphore,
        };
        evaluate_capabilities(&probe, policy, gl_probe)
    }

    /// Locate a suitable memory type index for given type filter and property requirements.
    pub fn find_memory_type(
        &self,
        type_filter: u32,
        properties: vk::MemoryPropertyFlags,
    ) -> Result<u32, AtResult> {
        for i in 0..self.memory_properties.memory_type_count {
            if (type_filter & (1 << i)) != 0
                && (self.memory_properties.memory_types[i as usize].property_flags & properties)
                    == properties
            {
                return Ok(i);
            }
        }
        if properties.contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            let fallback = properties & !vk::MemoryPropertyFlags::HOST_COHERENT;
            for i in 0..self.memory_properties.memory_type_count {
                if (type_filter & (1 << i)) != 0
                    && (self.memory_properties.memory_types[i as usize].property_flags & fallback)
                        == fallback
                {
                    return Ok(i);
                }
            }
        }
        Err(AtResult::OutOfMemory)
    }

    /// Create an offscreen render pass targeting the given color attachment format.
    pub fn create_render_pass(&self, format: vk::Format) -> Result<vk::RenderPass, AtResult> {
        let attachment_desc = vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL);

        let color_attachment_ref = vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);

        let color_attachments = [color_attachment_ref];
        let subpass_desc = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&color_attachments);

        let dependency0 = vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::TRANSFER,
            )
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE);

        let dependency1 = vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ);

        let attachments = [attachment_desc];
        let subpasses = [subpass_desc];
        let dependencies = [dependency0, dependency1];

        let render_pass_info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses)
            .dependencies(&dependencies);

        unsafe {
            self.device
                .create_render_pass(&render_pass_info, None)
                .map_err(|_| AtResult::DeviceLost)
        }
    }

    /// Allocate an offscreen render target: optimal device image, framebuffer, and host-visible readback buffer.
    pub fn create_target(
        &self,
        render_pass: vk::RenderPass,
        width: u32,
        height: u32,
        pixel_format: AtPixelFormat,
    ) -> Result<OffscreenTarget, AtResult> {
        if width == 0 || height == 0 {
            return Err(AtResult::InvalidArgument);
        }

        let format = pixel_format_to_vk(pixel_format)?;
        let stride = width.checked_mul(4).ok_or(AtResult::InvalidArgument)?;
        let byte_size = stride
            .checked_mul(height)
            .ok_or(AtResult::InvalidArgument)? as usize;
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let properties = unsafe {
            self.instance.get_physical_device_image_format_properties(
                self.physical_device,
                format,
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                usage,
                vk::ImageCreateFlags::empty(),
            )
        }
        .map_err(|err| match err {
            vk::Result::ERROR_FORMAT_NOT_SUPPORTED => AtResult::Unsupported,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
                AtResult::OutOfMemory
            }
            _ => AtResult::DeviceLost,
        })?;
        if width > properties.max_extent.width || height > properties.max_extent.height {
            return Err(AtResult::Unsupported);
        }

        // 1. Color attachment image (optimal tiling)
        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { self.device.create_image(&image_info, None) }
            .map_err(|_| AtResult::OutOfMemory)?;

        let mem_reqs = unsafe { self.device.get_image_memory_requirements(image) };
        let mem_type_index = match self.find_memory_type(
            mem_reqs.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ) {
            Ok(index) => index,
            Err(err) => {
                unsafe { self.device.destroy_image(image, None) };
                return Err(err);
            }
        };

        let alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(mem_reqs.size)
            .memory_type_index(mem_type_index);

        let image_memory = match unsafe { self.device.allocate_memory(&alloc_info, None) } {
            Ok(m) => m,
            Err(_) => {
                unsafe {
                    self.device.destroy_image(image, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        if unsafe { self.device.bind_image_memory(image, image_memory, 0) }.is_err() {
            unsafe {
                self.device.destroy_image(image, None);
                self.device.free_memory(image_memory, None);
            }
            return Err(AtResult::DeviceLost);
        }

        // 2. Image view
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .components(vk::ComponentMapping::default())
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });

        let image_view = match unsafe { self.device.create_image_view(&view_info, None) } {
            Ok(v) => v,
            Err(_) => {
                unsafe {
                    self.device.destroy_image(image, None);
                    self.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        // 3. Framebuffer
        let attachments = [image_view];
        let fb_info = vk::FramebufferCreateInfo::default()
            .render_pass(render_pass)
            .attachments(&attachments)
            .width(width)
            .height(height)
            .layers(1);

        let framebuffer = match unsafe { self.device.create_framebuffer(&fb_info, None) } {
            Ok(fb) => fb,
            Err(_) => {
                unsafe {
                    self.device.destroy_image_view(image_view, None);
                    self.device.destroy_image(image, None);
                    self.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        // 4. Host-visible readback buffer
        let buffer_info = vk::BufferCreateInfo::default()
            .size(byte_size as u64)
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);

        let host_buffer = match unsafe { self.device.create_buffer(&buffer_info, None) } {
            Ok(b) => b,
            Err(_) => {
                unsafe {
                    self.device.destroy_framebuffer(framebuffer, None);
                    self.device.destroy_image_view(image_view, None);
                    self.device.destroy_image(image, None);
                    self.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let buf_reqs = unsafe { self.device.get_buffer_memory_requirements(host_buffer) };
        let host_mem_type_index = match self.find_memory_type(
            buf_reqs.memory_type_bits,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        ) {
            Ok(index) => index,
            Err(err) => {
                unsafe {
                    self.device.destroy_buffer(host_buffer, None);
                    self.device.destroy_framebuffer(framebuffer, None);
                    self.device.destroy_image_view(image_view, None);
                    self.device.destroy_image(image, None);
                    self.device.free_memory(image_memory, None);
                }
                return Err(err);
            }
        };

        let host_alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(buf_reqs.size)
            .memory_type_index(host_mem_type_index);

        let host_memory = match unsafe { self.device.allocate_memory(&host_alloc_info, None) } {
            Ok(m) => m,
            Err(_) => {
                unsafe {
                    self.device.destroy_buffer(host_buffer, None);
                    self.device.destroy_framebuffer(framebuffer, None);
                    self.device.destroy_image_view(image_view, None);
                    self.device.destroy_image(image, None);
                    self.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        if unsafe { self.device.bind_buffer_memory(host_buffer, host_memory, 0) }.is_err() {
            unsafe {
                self.device.free_memory(host_memory, None);
                self.device.destroy_buffer(host_buffer, None);
                self.device.destroy_framebuffer(framebuffer, None);
                self.device.destroy_image_view(image_view, None);
                self.device.destroy_image(image, None);
                self.device.free_memory(image_memory, None);
            }
            return Err(AtResult::DeviceLost);
        }

        let target_id = self.next_target_id.fetch_add(1, Ordering::Relaxed);
        self.device_bytes_allocated
            .fetch_add(mem_reqs.size, Ordering::Relaxed);
        self.host_bytes_allocated
            .fetch_add(buf_reqs.size, Ordering::Relaxed);

        Ok(OffscreenTarget {
            id: target_id,
            width,
            height,
            format,
            pixel_format,
            image,
            image_memory,
            image_view,
            framebuffer,
            host_buffer,
            host_memory,
            byte_size,
            device_alloc_bytes: mem_reqs.size,
            host_alloc_bytes: buf_reqs.size,
            stride,
        })
    }

    /// Record a clear pass to the given color, transition, copy to host buffer, and read back pixels.
    pub fn clear_and_readback(
        &self,
        target: &OffscreenTarget,
        render_pass: vk::RenderPass,
        color_rgba: u32,
    ) -> Result<Vec<u8>, AtResult> {
        self.readback_pass(
            target,
            render_pass,
            color_rgba,
            &mut [],
            &mut [],
            &mut [],
            &mut [],
            &[],
            &mut [],
            None,
            AtRect::default(),
        )
    }

    fn readback_pass(
        &self,
        target: &OffscreenTarget,
        render_pass: vk::RenderPass,
        color_rgba: u32,
        masks: &mut [MaskDraw<'_>],
        images_below_bg: &mut [MaskDraw<'_>],
        images_below_text: &mut [MaskDraw<'_>],
        images_above_text: &mut [MaskDraw<'_>],
        backgrounds: &[AtBgRect],
        background_draws: &mut [Option<MaskDraw<'_>>],
        full_background: Option<usize>,
        clip: AtRect,
    ) -> Result<Vec<u8>, AtResult> {
        self.reap_submissions();
        if self.force_device_lost_flag.load(Ordering::Acquire) {
            return Err(AtResult::DeviceLost);
        }
        {
            let mut state = self
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.try_begin_submission()?;
        }

        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);

        let cmd = unsafe { self.device.allocate_command_buffers(&alloc_info) }
            .map_err(|_| AtResult::OutOfMemory)?[0];

        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);

        unsafe {
            if self.device.begin_command_buffer(cmd, &begin_info).is_err() {
                self.device.free_command_buffers(self.command_pool, &[cmd]);
                return Err(AtResult::DeviceLost);
            }
        }

        let clear_color = clear_color_from_u32(color_rgba, target.pixel_format);
        let clear_values = [vk::ClearValue { color: clear_color }];
        let rp_begin = vk::RenderPassBeginInfo::default()
            .render_pass(render_pass)
            .framebuffer(target.framebuffer)
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: target.width,
                    height: target.height,
                },
            })
            .clear_values(&clear_values);

        unsafe {
            self.device
                .cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);
            for image in images_below_bg.iter() {
                image.record(cmd, target);
            }
            for (index, bg) in backgrounds.iter().enumerate() {
                if Some(index) == full_background || bg.color_rgba.to_ne_bytes()[3] == 0 {
                    continue;
                }
                if let Some(draw) = background_draws.get(index).and_then(Option::as_ref) {
                    draw.record(cmd, target);
                    continue;
                }
                let x0 = i64::from(bg.rect.x).max(i64::from(clip.x)).max(0);
                let y0 = i64::from(bg.rect.y).max(i64::from(clip.y)).max(0);
                let x1 = (i64::from(bg.rect.x) + i64::from(bg.rect.width))
                    .min(i64::from(clip.x) + i64::from(clip.width))
                    .min(i64::from(target.width));
                let y1 = (i64::from(bg.rect.y) + i64::from(bg.rect.height))
                    .min(i64::from(clip.y) + i64::from(clip.height))
                    .min(i64::from(target.height));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let attachment = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .color_attachment(0)
                    .clear_value(vk::ClearValue {
                        color: clear_color_from_u32(bg.color_rgba, target.pixel_format),
                    });
                let rect = vk::ClearRect::default()
                    .rect(vk::Rect2D {
                        offset: vk::Offset2D {
                            x: x0 as i32,
                            y: y0 as i32,
                        },
                        extent: vk::Extent2D {
                            width: (x1 - x0) as u32,
                            height: (y1 - y0) as u32,
                        },
                    })
                    .base_array_layer(0)
                    .layer_count(1);
                self.device
                    .cmd_clear_attachments(cmd, &[attachment], &[rect]);
            }
            for image in images_below_text.iter() {
                image.record(cmd, target);
            }
            for mask in masks.iter() {
                mask.record(cmd, target);
            }
            for image in images_above_text.iter() {
                image.record(cmd, target);
            }
            self.device.cmd_end_render_pass(cmd);

            let copy_region = vk::BufferImageCopy::default()
                .buffer_offset(0)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: target.width,
                    height: target.height,
                    depth: 1,
                });

            self.device.cmd_copy_image_to_buffer(
                cmd,
                target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                target.host_buffer,
                &[copy_region],
            );

            let buffer_barrier = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(target.host_buffer)
                .offset(0)
                .size(vk::WHOLE_SIZE);

            let barriers = [buffer_barrier];
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[],
                &barriers,
                &[],
            );

            if self.device.end_command_buffer(cmd).is_err() {
                self.device.free_command_buffers(self.command_pool, &[cmd]);
                return Err(AtResult::DeviceLost);
            }
        }

        let fence_info = vk::FenceCreateInfo::default();
        let fence = match unsafe { self.device.create_fence(&fence_info, None) } {
            Ok(fence) => fence,
            Err(_) => {
                unsafe { self.device.free_command_buffers(self.command_pool, &[cmd]) };
                return Err(AtResult::OutOfMemory);
            }
        };

        let mut submitted_draws = Vec::new();
        let mut draw_bytes = 0u64;
        for draw in background_draws
            .iter_mut()
            .flatten()
            .filter_map(|d| d.take_handles())
            .chain(images_below_bg.iter_mut().filter_map(|d| d.take_handles()))
            .chain(images_below_text.iter_mut().filter_map(|d| d.take_handles()))
            .chain(masks.iter_mut().filter_map(|d| d.take_handles()))
            .chain(images_above_text.iter_mut().filter_map(|d| d.take_handles()))
        {
            draw_bytes = draw_bytes.saturating_add(draw.1);
            submitted_draws.push(draw.0);
        }

        let cmds = [cmd];
        let submit_info = vk::SubmitInfo::default().command_buffers(&cmds);

        let submit_res = unsafe { self.device.queue_submit(self.queue, &[submit_info], fence) };
        if let Err(err) = submit_res {
            let reason = if err == vk::Result::ERROR_DEVICE_LOST {
                QuarantineReason::DeviceLost
            } else {
                QuarantineReason::SubmitError
            };
            let mut state = self
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.quarantine(QuarantinedBatch {
                fence,
                cmd,
                command_pool: self.command_pool,
                draws: submitted_draws,
                extra_buffers: Vec::new(),
                extra_images: Vec::new(),
                extra_semaphores: Vec::new(),
                referenced_target_id: Some(target.id),
                bytes: draw_bytes,
                reason,
            });
            return Err(if reason == QuarantineReason::DeviceLost {
                AtResult::DeviceLost
            } else {
                AtResult::NotReady
            });
        }

        let wait_res = unsafe {
            self.device
                .wait_for_fences(&[fence], true, self.fence_wait_timeout_ns)
        };
        if let Err(err) = wait_res {
            // W0-L AT05: Retain fence, command buffer, and all submitted draw/target
            // resources in the bounded quarantine ledger until verified idle or device drop.
            let reason = if err == vk::Result::TIMEOUT {
                QuarantineReason::WaitTimeout
            } else {
                QuarantineReason::DeviceLost
            };
            let mut state = self
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.quarantine(QuarantinedBatch {
                fence,
                cmd,
                command_pool: self.command_pool,
                draws: submitted_draws,
                extra_buffers: Vec::new(),
                extra_images: Vec::new(),
                extra_semaphores: Vec::new(),
                referenced_target_id: Some(target.id),
                bytes: draw_bytes,
                reason,
            });
            return Err(if reason == QuarantineReason::WaitTimeout {
                AtResult::NotReady
            } else {
                AtResult::DeviceLost
            });
        }

        unsafe {
            for mut draw in submitted_draws {
                draw.destroy(&self.device);
            }
            self.device.destroy_fence(fence, None);
            self.device.free_command_buffers(self.command_pool, &[cmd]);
        }
        {
            let mut state = self
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.record_retired();
        }
        self.gpu_copy_bytes
            .fetch_add(target.byte_size as u64, Ordering::Relaxed);
        self.diagnostic_readback_bytes
            .fetch_add(target.byte_size as u64, Ordering::Relaxed);

        let mut output = Vec::new();
        output
            .try_reserve_exact(target.byte_size)
            .map_err(|_| AtResult::OutOfMemory)?;
        output.resize(target.byte_size, 0);
        unsafe {
            let mapped = self
                .device
                .map_memory(
                    target.host_memory,
                    0,
                    vk::WHOLE_SIZE,
                    vk::MemoryMapFlags::empty(),
                )
                .map_err(|_| AtResult::DeviceLost)?;

            let range = vk::MappedMemoryRange::default()
                .memory(target.host_memory)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            if self
                .device
                .invalidate_mapped_memory_ranges(&[range])
                .is_err()
            {
                self.device.unmap_memory(target.host_memory);
                return Err(AtResult::DeviceLost);
            }

            std::ptr::copy_nonoverlapping(
                mapped as *const u8,
                output.as_mut_ptr(),
                target.byte_size,
            );
            self.device.unmap_memory(target.host_memory);
        }

        Ok(output)
    }
}

const MAX_GPU_MASKS_PER_BATCH: usize = 1024;
// Bound descriptor pools and pipeline objects even for tiny glyphs below the byte cap.
pub(crate) const MAX_GPU_MASKS_PER_FRAME: usize = 16 * MAX_GPU_MASKS_PER_BATCH;
pub(crate) const MAX_GPU_BG_RECTS: usize = 1024;
pub(crate) const MAX_GPU_MASK_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_GPU_IMAGES: usize = 128;

// Strictly bounded subset: otherwise retain the existing CPU crop/scale semantics.
pub(crate) fn image_gpu_eligible(
    run: &AtImageRun,
    image: &StoredImage,
    target: &OffscreenTarget,
    max_storage_bytes: usize,
) -> bool {
    image_gpu_eligible_dims(run, image, target.width, target.height, max_storage_bytes)
}

pub(crate) fn image_gpu_eligible_dims(
    run: &AtImageRun,
    image: &StoredImage,
    target_width: u32,
    target_height: u32,
    max_storage_bytes: usize,
) -> bool {
    let src = run.src_rect;
    let dst = run.dst_rect;
    let size = (image.stride as usize).checked_mul(image.height as usize);
    cfg!(target_endian = "little")
        && matches!(image.format, AtPixelFormat::Rgba8 | AtPixelFormat::Bgra8)
        && image.width > 0
        && image.height > 0
        && target_width <= 4096
        && target_height <= 4096
        && image.stride % 4 == 0
        && (image.stride as u64) >= u64::from(image.width) * 4
        && size == Some(image.data.len())
        && size.is_some_and(|n| n > 0 && n <= MAX_GPU_MASK_BYTES && n <= max_storage_bytes)
        && src.x >= 0
        && src.y >= 0
        && src.width > 0
        && src.height > 0
        && dst.width > 0
        && dst.height > 0
        && src.width <= 4096
        && src.height <= 4096
        && dst.width <= 4096
        && dst.height <= 4096
        && i64::from(src.x) + i64::from(src.width) <= i64::from(image.width)
        && i64::from(src.y) + i64::from(src.height) <= i64::from(image.height)
        && i64::from(target_width) - i64::from(dst.x) <= i64::from(i32::MAX)
        && i64::from(target_height) - i64::from(dst.y) <= i64::from(i32::MAX)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MaskPush {
    origin: [i32; 2],
    size: [u32; 2],
    color: [f32; 4],
    source_origin: [i32; 2],
    source_size: [u32; 2],
    stride_words: u32,
    swap_red_blue: u32,
}

// Temporary resources are held until submitted batch has waited on its fence or quarantined.
struct MaskDraw<'a> {
    ctx: &'a VulkanContext,
    handles: Option<VkDrawHandles>,
    items: Vec<(vk::DescriptorSet, MaskPush)>,
    alloc_bytes: u64,
    clip: vk::Rect2D,
}

impl<'a> MaskDraw<'a> {
    fn take_handles(&mut self) -> Option<(VkDrawHandles, u64)> {
        self.handles.take().map(|h| (h, self.alloc_bytes))
    }

    // Batches share a render pass and submission fence. Keep painter order across
    // pool boundaries; an early error drops every previously prepared batch.
    fn glyph_batches(
        ctx: &'a VulkanContext,
        pass: vk::RenderPass,
        runs: &[(&AtTextRun, &StoredGlyph)],
        clip: AtRect,
        pixel_format: AtPixelFormat,
    ) -> Result<Vec<Self>, AtResult> {
        let chunks = runs.chunks(MAX_GPU_MASKS_PER_BATCH);
        let mut batches = Vec::new();
        batches
            .try_reserve_exact(chunks.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        let mut sources = Vec::new();
        sources
            .try_reserve_exact(runs.len().min(MAX_GPU_MASKS_PER_BATCH))
            .map_err(|_| AtResult::OutOfMemory)?;
        for chunk in chunks {
            sources.clear();
            for (run, glyph) in chunk {
                let push = Self::glyph_push(run, glyph, pixel_format)?;
                sources.push((glyph.data.as_slice(), push));
            }
            batches.push(Self::new_sources(ctx, pass, &sources, MASK_FRAG_SPV, clip)?);
        }
        Ok(batches)
    }

    fn glyph_push(
        run: &AtTextRun,
        glyph: &StoredGlyph,
        pixel_format: AtPixelFormat,
    ) -> Result<MaskPush, AtResult> {
        let count = glyph
            .width
            .checked_mul(glyph.height)
            .ok_or(AtResult::InvalidArgument)? as usize;
        if glyph.format != AtGlyphFormat::MonochromeMask
            || count == 0
            || count != glyph.data.len()
            || glyph.width > i32::MAX as u32
            || glyph.height > i32::MAX as u32
        {
            return Err(AtResult::InvalidArgument);
        }
        let [r, g, b, a] = run.color_rgba.to_ne_bytes();
        // Match the raw RGBA readback contract of clear_color_from_u32 on BGRA attachments.
        let (r, b) = if pixel_format == AtPixelFormat::Bgra8 {
            (b, r)
        } else {
            (r, b)
        };
        Ok(MaskPush {
            origin: [run.x, run.y],
            size: [glyph.width, glyph.height],
            color: [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0],
            source_origin: [0; 2],
            source_size: [0; 2],
            stride_words: 0,
            swap_red_blue: 0,
        })
    }

    fn new_image(
        ctx: &'a VulkanContext,
        pass: vk::RenderPass,
        target_width: u32,
        target_height: u32,
        target_pixel_format: AtPixelFormat,
        run: &AtImageRun,
        image: &StoredImage,
        clip: AtRect,
    ) -> Result<Self, AtResult> {
        let limit = unsafe { ctx.instance.get_physical_device_properties(ctx.physical_device) }
            .limits.max_storage_buffer_range as usize;
        if !image_gpu_eligible_dims(run, image, target_width, target_height, limit) {
            return Err(AtResult::InvalidArgument);
        }
        Self::new_source(
            ctx,
            pass,
            &image.data,
            MaskPush {
                origin: [run.dst_rect.x, run.dst_rect.y],
                size: [run.dst_rect.width, run.dst_rect.height],
                color: [0.0; 4],
                source_origin: [run.src_rect.x, run.src_rect.y],
                source_size: [run.src_rect.width, run.src_rect.height],
                stride_words: image.stride / 4,
                swap_red_blue: u32::from(image.format != target_pixel_format),
            },
            IMAGE_FRAG_SPV,
            clip,
        )
    }

    fn new_solid_background(
        ctx: &'a VulkanContext,
        pass: vk::RenderPass,
        target_width: u32,
        target_height: u32,
        target_pixel_format: AtPixelFormat,
        bg: &AtBgRect,
        clip: AtRect,
    ) -> Result<Self, AtResult> {
        let [r, g, b, a] = bg.color_rgba.to_ne_bytes();
        if a == 0
            || a == 255
            || bg.rect.width == 0
            || bg.rect.height == 0
            || bg.rect.width > 4096
            || bg.rect.height > 4096
            || target_width > 4096
            || target_height > 4096
            || i64::from(target_width) - i64::from(bg.rect.x) > i64::from(i32::MAX)
            || i64::from(target_height) - i64::from(bg.rect.y) > i64::from(i32::MAX)
        {
            return Err(AtResult::InvalidArgument);
        }
        let mut pixel = [
            ((u32::from(r) * u32::from(a) + 127) / 255) as u8,
            ((u32::from(g) * u32::from(a) + 127) / 255) as u8,
            ((u32::from(b) * u32::from(a) + 127) / 255) as u8,
            a,
        ];
        if target_pixel_format == AtPixelFormat::Bgra8 {
            pixel.swap(0, 2);
        }
        Self::new_source(
            ctx,
            pass,
            &pixel,
            MaskPush {
                origin: [bg.rect.x, bg.rect.y],
                size: [bg.rect.width, bg.rect.height],
                color: [0.0; 4],
                source_origin: [0, 0],
                source_size: [1, 1],
                stride_words: 1,
                swap_red_blue: 0,
            },
            IMAGE_FRAG_SPV,
            clip,
        )
    }

    fn new_source(
        ctx: &'a VulkanContext,
        pass: vk::RenderPass,
        data: &[u8],
        push: MaskPush,
        frag_spv: &[u32],
        clip: AtRect,
    ) -> Result<Self, AtResult> {
        Self::new_sources(ctx, pass, &[(data, push)], frag_spv, clip)
    }

    fn new_sources(
        ctx: &'a VulkanContext,
        pass: vk::RenderPass,
        sources: &[(&[u8], MaskPush)],
        frag_spv: &[u32],
        clip: AtRect,
    ) -> Result<Self, AtResult> {
        let limits = unsafe { ctx.instance.get_physical_device_properties(ctx.physical_device) }.limits;
        let alignment = limits.min_storage_buffer_offset_alignment.max(4) as usize;
        // Each shader sees its own word-padded slice. Device-required gaps
        // count toward the allocation, not the existing mask payload budget.
        let mut ranges = Vec::new();
        ranges.try_reserve_exact(sources.len()).map_err(|_| AtResult::OutOfMemory)?;
        let mut byte_size = 0usize;
        let mut payload = 0usize;
        for (data, _) in sources {
            let size = data.len().checked_next_multiple_of(4).ok_or(AtResult::InvalidArgument)?;
            payload = payload.checked_add(size).ok_or(AtResult::InvalidArgument)?;
            if size == 0 || payload > MAX_GPU_MASK_BYTES {
                return Err(AtResult::InvalidArgument);
            }
            if size > limits.max_storage_buffer_range as usize {
                return Err(AtResult::Unsupported);
            }
            let offset = byte_size
                .checked_next_multiple_of(alignment)
                .ok_or(AtResult::InvalidArgument)?;
            byte_size = offset.checked_add(size).ok_or(AtResult::InvalidArgument)?;
            ranges.push((offset, size));
        }
        let mut draw = Self {
            ctx,
            handles: Some(VkDrawHandles {
                buffer: vk::Buffer::null(),
                memory: vk::DeviceMemory::null(),
                set_layout: vk::DescriptorSetLayout::null(),
                pool: vk::DescriptorPool::null(),
                layout: vk::PipelineLayout::null(),
                vert: vk::ShaderModule::null(),
                frag: vk::ShaderModule::null(),
                pipeline: vk::Pipeline::null(),
            }),
            items: Vec::new(),
            alloc_bytes: byte_size as u64,
            clip: vk::Rect2D {
                offset: vk::Offset2D {
                    x: clip.x,
                    y: clip.y,
                },
                extent: vk::Extent2D {
                    width: clip.width,
                    height: clip.height,
                },
            },
        };
        draw.items.try_reserve_exact(sources.len()).map_err(|_| AtResult::OutOfMemory)?;
        let device = &ctx.device;
        let h = draw.handles.as_mut().unwrap();
        let buffer_info = vk::BufferCreateInfo::default()
            .size(byte_size as u64)
            .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        h.buffer = unsafe { device.create_buffer(&buffer_info, None) }
            .map_err(|_| AtResult::OutOfMemory)?;
        let req = unsafe { device.get_buffer_memory_requirements(h.buffer) };
        draw.alloc_bytes = req.size;
        let index =
            ctx.find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::HOST_VISIBLE)?;
        h.memory = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index),
                None,
            )
        }
        .map_err(|_| AtResult::OutOfMemory)?;
        unsafe { device.bind_buffer_memory(h.buffer, h.memory, 0) }
            .map_err(|_| AtResult::DeviceLost)?;
        unsafe {
            let ptr = device
                .map_memory(h.memory, 0, req.size, vk::MemoryMapFlags::empty())
                .map_err(|_| AtResult::DeviceLost)? as *mut u8;
            for ((data, _), &(offset, size)) in sources.iter().zip(&ranges) {
                let dst = ptr.add(offset);
                std::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
                std::ptr::write_bytes(dst.add(data.len()), 0, size - data.len());
            }
            let flush = device.flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                .memory(h.memory)
                .offset(0)
                .size(vk::WHOLE_SIZE)]);
            device.unmap_memory(h.memory);
            flush.map_err(|_| AtResult::DeviceLost)?;
        }
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        h.set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        let pool_sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::STORAGE_BUFFER,
            descriptor_count: sources.len() as u32,
        }];
        h.pool = unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .pool_sizes(&pool_sizes)
                    .max_sets(sources.len() as u32),
                None,
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        let mut layouts = Vec::new();
        layouts.try_reserve_exact(sources.len()).map_err(|_| AtResult::OutOfMemory)?;
        layouts.resize(sources.len(), h.set_layout);
        let sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(h.pool)
                    .set_layouts(&layouts),
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        for ((set, (offset, size)), &(_, push)) in sets.into_iter().zip(ranges).zip(sources) {
            let descriptor = [vk::DescriptorBufferInfo::default()
                .buffer(h.buffer)
                .offset(offset as u64)
                .range(size as u64)];
            unsafe {
                device.update_descriptor_sets(
                    &[vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&descriptor)],
                    &[],
                );
            }
            draw.items.push((set, push));
        }
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(std::mem::size_of::<MaskPush>() as u32)];
        h.layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[h.set_layout])
                    .push_constant_ranges(&ranges),
                None,
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        h.vert = unsafe {
            device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(MASK_VERT_SPV),
                None,
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        h.frag = unsafe {
            device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(frag_spv),
                None,
            )
        }
        .map_err(|_| AtResult::DeviceLost)?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(h.vert)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(h.frag)
                .name(c"main"),
        ];
        let vertex = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let attachments = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
        let dynamics = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamics);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(h.layout)
            .render_pass(pass);
        h.pipeline =
            unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) }
                .map_err(|(_, _)| AtResult::DeviceLost)?[0];
        Ok(draw)
    }

    fn record(&self, cmd: vk::CommandBuffer, target: &OffscreenTarget) {
        self.record_dims(cmd, target.width, target.height);
    }

    fn record_dims(&self, cmd: vk::CommandBuffer, width: u32, height: u32) {
        let Some(h) = self.handles.as_ref() else {
            return;
        };
        let device = &self.ctx.device;
        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, h.pipeline);
            device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: width as f32,
                    height: height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            for (set, push) in &self.items {
                // The vertex shader emits a full-screen triangle. Reject pixels
                // outside the destination before invoking the fragment shader.
                let x = i64::from(push.origin[0]);
                let y = i64::from(push.origin[1]);
                let cx = i64::from(self.clip.offset.x);
                let cy = i64::from(self.clip.offset.y);
                let left = x.max(cx).max(0);
                let top = y.max(cy).max(0);
                let right = (x + i64::from(push.size[0]))
                    .min(cx + i64::from(self.clip.extent.width)).min(i64::from(width));
                let bottom = (y + i64::from(push.size[1]))
                    .min(cy + i64::from(self.clip.extent.height)).min(i64::from(height));
                if right <= left || bottom <= top {
                    continue;
                }
                let scissor = vk::Rect2D {
                    offset: vk::Offset2D { x: left as i32, y: top as i32 },
                    extent: vk::Extent2D {
                        width: (right - left) as u32,
                        height: (bottom - top) as u32,
                    },
                };
                device.cmd_set_scissor(cmd, 0, &[scissor]);
                device.cmd_bind_descriptor_sets(
                    cmd, vk::PipelineBindPoint::GRAPHICS, h.layout, 0, &[*set], &[],
                );
                device.cmd_push_constants(
                    cmd,
                    h.layout,
                    vk::ShaderStageFlags::FRAGMENT,
                    0,
                    std::slice::from_raw_parts(
                        (push as *const MaskPush).cast::<u8>(),
                        std::mem::size_of::<MaskPush>(),
                    ),
                );
                device.cmd_draw(cmd, 3, 1, 0, 0);
            }
        }
    }
}

impl Drop for MaskDraw<'_> {
    fn drop(&mut self) {
        if let Some(mut h) = self.handles.take() {
            unsafe {
                h.destroy(&self.ctx.device);
            }
        }
    }
}

impl Drop for VulkanContext {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            let (in_flight, quarantined) = {
                let mut state = self
                    .submission_state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                (
                    std::mem::take(&mut state.in_flight),
                    state.quarantine.drain_all(),
                )
            };
            for mut batch in in_flight.into_iter().chain(quarantined.into_iter()) {
                batch.destroy(&self.device);
            }
            if self.command_pool != vk::CommandPool::null() {
                self.device.destroy_command_pool(self.command_pool, None);
                self.command_pool = vk::CommandPool::null();
            }
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

/// Offscreen render target containing optimal image attachment, framebuffer, and host-visible readback buffer.
pub struct OffscreenTarget {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub pixel_format: AtPixelFormat,
    pub image: vk::Image,
    pub image_memory: vk::DeviceMemory,
    pub image_view: vk::ImageView,
    pub framebuffer: vk::Framebuffer,
    pub host_buffer: vk::Buffer,
    pub host_memory: vk::DeviceMemory,
    pub byte_size: usize,
    pub device_alloc_bytes: u64,
    pub host_alloc_bytes: u64,
    pub stride: u32,
}

unsafe impl Send for OffscreenTarget {}
unsafe impl Sync for OffscreenTarget {}

impl OffscreenTarget {
    /// Explicitly destroy all allocated Vulkan resources in reverse order.
    ///
    /// # Safety
    /// The caller must ensure that `device` matches the Vulkan device used to allocate
    /// these resources, and that any queue operations referencing these handles have completed.
    pub unsafe fn destroy(&mut self, device: &Device) {
        if self.framebuffer != vk::Framebuffer::null() {
            device.destroy_framebuffer(self.framebuffer, None);
            self.framebuffer = vk::Framebuffer::null();
        }
        if self.image_view != vk::ImageView::null() {
            device.destroy_image_view(self.image_view, None);
            self.image_view = vk::ImageView::null();
        }
        if self.image != vk::Image::null() {
            device.destroy_image(self.image, None);
            self.image = vk::Image::null();
        }
        if self.image_memory != vk::DeviceMemory::null() {
            device.free_memory(self.image_memory, None);
            self.image_memory = vk::DeviceMemory::null();
        }
        if self.host_buffer != vk::Buffer::null() {
            device.destroy_buffer(self.host_buffer, None);
            self.host_buffer = vk::Buffer::null();
        }
        if self.host_memory != vk::DeviceMemory::null() {
            device.free_memory(self.host_memory, None);
            self.host_memory = vk::DeviceMemory::null();
        }
    }
}

/// Exportable opaque-FD Vulkan slot target + binary semaphores for Vulkan->GL interop.
pub struct OpaqueFdSlotTarget {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub pixel_format: AtPixelFormat,
    pub image: vk::Image,
    pub image_memory: vk::DeviceMemory,
    pub image_view: vk::ImageView,
    pub framebuffer: vk::Framebuffer,
    pub allocation_size: u64,
    pub binding_offset: u64,
    pub dedicated_allocation: bool,
    pub producer_semaphore: vk::Semaphore,
    pub consumer_semaphore: vk::Semaphore,
    pub needs_reacquire: bool,
    pub pending_consumer_sync: Option<(AtSyncHandleKind, OwnedFd)>,
}

unsafe impl Send for OpaqueFdSlotTarget {}
unsafe impl Sync for OpaqueFdSlotTarget {}

impl OpaqueFdSlotTarget {
    pub unsafe fn destroy(&mut self, device: &Device) {
        self.pending_consumer_sync = None;
        if self.producer_semaphore != vk::Semaphore::null() {
            device.destroy_semaphore(self.producer_semaphore, None);
            self.producer_semaphore = vk::Semaphore::null();
        }
        if self.consumer_semaphore != vk::Semaphore::null() {
            device.destroy_semaphore(self.consumer_semaphore, None);
            self.consumer_semaphore = vk::Semaphore::null();
        }
        if self.framebuffer != vk::Framebuffer::null() {
            device.destroy_framebuffer(self.framebuffer, None);
            self.framebuffer = vk::Framebuffer::null();
        }
        if self.image_view != vk::ImageView::null() {
            device.destroy_image_view(self.image_view, None);
            self.image_view = vk::ImageView::null();
        }
        if self.image != vk::Image::null() {
            device.destroy_image(self.image, None);
            self.image = vk::Image::null();
        }
        if self.image_memory != vk::DeviceMemory::null() {
            device.free_memory(self.image_memory, None);
            self.image_memory = vk::DeviceMemory::null();
        }
    }
}

/// Exportable DMA-BUF slot target backed by a DRM-format-modifier image (preferring linear).
pub struct DmabufSlotTarget {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub pixel_format: AtPixelFormat,
    pub image: vk::Image,
    pub image_memory: vk::DeviceMemory,
    pub image_view: vk::ImageView,
    pub framebuffer: vk::Framebuffer,
    pub allocation_size: u64,
    pub drm_format_modifier: u64,
    pub plane_count: u32,
    pub plane_offsets: [u64; 4],
    pub plane_strides: [u64; 4],
    pub fourcc: u32,
    pub consumer_semaphore: vk::Semaphore,
    pub needs_reacquire: bool,
    pub pending_consumer_sync: Option<(AtSyncHandleKind, OwnedFd)>,
}

unsafe impl Send for DmabufSlotTarget {}
unsafe impl Sync for DmabufSlotTarget {}

impl DmabufSlotTarget {
    pub unsafe fn destroy(&mut self, device: &Device) {
        self.pending_consumer_sync = None;
        if self.consumer_semaphore != vk::Semaphore::null() {
            device.destroy_semaphore(self.consumer_semaphore, None);
            self.consumer_semaphore = vk::Semaphore::null();
        }
        if self.framebuffer != vk::Framebuffer::null() {
            device.destroy_framebuffer(self.framebuffer, None);
            self.framebuffer = vk::Framebuffer::null();
        }
        if self.image_view != vk::ImageView::null() {
            device.destroy_image_view(self.image_view, None);
            self.image_view = vk::ImageView::null();
        }
        if self.image != vk::Image::null() {
            device.destroy_image(self.image, None);
            self.image = vk::Image::null();
        }
        if self.image_memory != vk::DeviceMemory::null() {
            device.free_memory(self.image_memory, None);
            self.image_memory = vk::DeviceMemory::null();
        }
    }
}

/// D2 high-level offscreen Vulkan pipeline foundation.
pub struct VulkanPipelineFoundation {
    pub context: Arc<VulkanContext>,
    pub render_pass: vk::RenderPass,
    pub external_render_pass: vk::RenderPass,
    pub format: vk::Format,
    pub pixel_format: AtPixelFormat,
}

unsafe impl Send for VulkanPipelineFoundation {}
unsafe impl Sync for VulkanPipelineFoundation {}

impl VulkanPipelineFoundation {
    /// Create a new offscreen Vulkan pipeline foundation with selected color format.
    pub fn new(preferred_device: Option<&str>, pixel_format: AtPixelFormat) -> Result<Self, AtResult> {
        let context = Arc::new(VulkanContext::new(preferred_device)?);
        Self::from_context(context, pixel_format)
    }

    /// Create a pipeline foundation reusing an existing shared `VulkanContext`.
    pub fn from_context(
        context: Arc<VulkanContext>,
        pixel_format: AtPixelFormat,
    ) -> Result<Self, AtResult> {
        let format = pixel_format_to_vk(pixel_format)?;
        let render_pass = context.create_render_pass(format)?;
        let external_render_pass = Self::create_external_render_pass(&context, format)?;

        Ok(Self {
            context,
            render_pass,
            external_render_pass,
            format,
            pixel_format,
        })
    }

    fn create_external_render_pass(
        context: &VulkanContext,
        format: vk::Format,
    ) -> Result<vk::RenderPass, AtResult> {
        let attachment_desc = vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::GENERAL);

        let color_attachment_ref = vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        let color_attachments = [color_attachment_ref];
        let subpass_desc = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&color_attachments);
        let attachments = [attachment_desc];
        let subpasses = [subpass_desc];
        let rp_info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses);
        unsafe {
            context
                .device
                .create_render_pass(&rp_info, None)
                .map_err(|_| AtResult::DeviceLost)
        }
    }

    pub(crate) fn max_storage_buffer_range(&self) -> u32 {
        unsafe {
            self.context
                .instance
                .get_physical_device_properties(self.context.physical_device)
        }
        .limits
        .max_storage_buffer_range
    }

    /// Allocate an offscreen target matching this pipeline's format.
    pub fn create_target(&self, width: u32, height: u32) -> Result<OffscreenTarget, AtResult> {
        self.context
            .create_target(self.render_pass, width, height, self.pixel_format)
    }

    /// Record a clear pass to the target and read back the resulting pixels from host memory.
    pub fn render_clear(&self, target: &OffscreenTarget, color_rgba: u32) -> Result<Vec<u8>, AtResult> {
        self.context
            .clear_and_readback(target, self.render_pass, color_rgba)
    }

    /// Draw a prepared monochrome glyph on the GPU over a clear color, then read back the target.
    pub fn render_glyph_mask(
        &self,
        target: &OffscreenTarget,
        clear_color: u32,
        run: &AtTextRun,
        glyph: &StoredGlyph,
    ) -> Result<Vec<u8>, AtResult> {
        self.render_glyph_mask_clipped(
            target,
            clear_color,
            run,
            glyph,
            AtRect {
                x: 0,
                y: 0,
                width: target.width,
                height: target.height,
            },
        )
    }

    /// Draw inside a surface-normalized clip; clearing still covers the entire target.
    pub fn render_glyph_mask_clipped(
        &self,
        target: &OffscreenTarget,
        clear_color: u32,
        run: &AtTextRun,
        glyph: &StoredGlyph,
        clip: AtRect,
    ) -> Result<Vec<u8>, AtResult> {
        self.render_glyph_masks_clipped(target, clear_color, &[(run, glyph)], clip)
    }

    /// Draw prepared monochrome masks in run order in one pass and perform one readback.
    pub fn render_glyph_masks_clipped(
        &self,
        target: &OffscreenTarget,
        clear_color: u32,
        runs: &[(&AtTextRun, &StoredGlyph)],
        clip: AtRect,
    ) -> Result<Vec<u8>, AtResult> {
        if runs.is_empty() {
            return Err(AtResult::InvalidArgument);
        }
        self.render_backgrounds_and_glyphs_clipped(target, clear_color, &[], None, runs, clip)
    }

    /// Clear the full target, then draw opaque backgrounds in order beneath prepared masks.
    pub fn render_backgrounds_and_glyphs_clipped(
        &self,
        target: &OffscreenTarget,
        clear_color: u32,
        backgrounds: &[AtBgRect],
        full_background: Option<usize>,
        runs: &[(&AtTextRun, &StoredGlyph)],
        clip: AtRect,
    ) -> Result<Vec<u8>, AtResult> {
        self.render_layers_clipped(target, clear_color, backgrounds, full_background, runs, &[], clip)
    }

    // The byte limit covers every batch and image, including direct exports.
    fn validate_layer_payload(
        &self,
        width: u32,
        height: u32,
        runs: &[(&AtTextRun, &StoredGlyph)],
        images: &[(&AtImageRun, &StoredImage)],
    ) -> Result<(), AtResult> {
        if runs.len() > MAX_GPU_MASKS_PER_FRAME || images.len() > MAX_GPU_IMAGES {
            return Err(AtResult::InvalidArgument);
        }
        let mut bytes = 0usize;
        for (run, glyph) in runs {
            let count = (glyph.width as usize)
                .checked_mul(glyph.height as usize)
                .ok_or(AtResult::InvalidArgument)?;
            if glyph.format != AtGlyphFormat::MonochromeMask
                || count == 0
                || count != glyph.data.len()
                || glyph.width > i32::MAX as u32
                || glyph.height > i32::MAX as u32
                || i64::from(width) - i64::from(run.x) > i64::from(i32::MAX)
                || i64::from(height) - i64::from(run.y) > i64::from(i32::MAX)
            {
                return Err(AtResult::InvalidArgument);
            }
            bytes = bytes
                .checked_add(count.checked_next_multiple_of(4).ok_or(AtResult::InvalidArgument)?)
                .ok_or(AtResult::InvalidArgument)?;
            if bytes > MAX_GPU_MASK_BYTES {
                return Err(AtResult::InvalidArgument);
            }
        }
        let limit = self.max_storage_buffer_range() as usize;
        for (run, image) in images {
            if !image_gpu_eligible_dims(run, image, width, height, limit) {
                return Err(AtResult::InvalidArgument);
            }
            bytes = bytes.checked_add(image.data.len()).ok_or(AtResult::InvalidArgument)?;
            if bytes > MAX_GPU_MASK_BYTES {
                return Err(AtResult::InvalidArgument);
            }
        }
        Ok(())
    }

    /// Draw prepared image placements around backgrounds and glyphs in a single Vulkan pass.
    pub fn render_layers_clipped(
        &self,
        target: &OffscreenTarget,
        clear_color: u32,
        backgrounds: &[AtBgRect],
        full_background: Option<usize>,
        runs: &[(&AtTextRun, &StoredGlyph)],
        images: &[(&AtImageRun, &StoredImage)],
        clip: AtRect,
    ) -> Result<Vec<u8>, AtResult> {
        if target.format != self.format
            || target.pixel_format != self.pixel_format
            || clip.x < 0
            || clip.y < 0
            || i64::from(clip.x) + i64::from(clip.width) > i64::from(target.width)
            || i64::from(clip.y) + i64::from(clip.height) > i64::from(target.height)
        {
            return Err(AtResult::InvalidArgument);
        }
        if backgrounds.len().saturating_sub(usize::from(full_background.is_some()))
            > MAX_GPU_BG_RECTS
            || full_background.is_some_and(|index| {
                backgrounds.get(index).is_none_or(|bg| {
                    bg.rect.x != 0
                        || bg.rect.y != 0
                        || bg.rect.width != target.width
                        || bg.rect.height != target.height
                        || bg.color_rgba != clear_color
                })
            })
            || backgrounds.iter().enumerate().any(|(index, bg)| {
                let a = bg.color_rgba.to_ne_bytes()[3];
                Some(index) != full_background
                    && a > 0
                    && a < 255
                    && (bg.rect.width == 0
                        || bg.rect.height == 0
                        || bg.rect.width > 4096
                        || bg.rect.height > 4096
                        || target.width > 4096
                        || target.height > 4096
                        || i64::from(target.width) - i64::from(bg.rect.x) > i64::from(i32::MAX)
                        || i64::from(target.height) - i64::from(bg.rect.y) > i64::from(i32::MAX))
            })
        {
            return Err(AtResult::InvalidArgument);
        }
        self.validate_layer_payload(target.width, target.height, runs, images)?;
        let mut background_draws = Vec::new();
        background_draws
            .try_reserve_exact(backgrounds.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        for (index, bg) in backgrounds.iter().enumerate() {
            let a = bg.color_rgba.to_ne_bytes()[3];
            if Some(index) == full_background || a == 0 || a == 255 {
                background_draws.push(None);
            } else {
                background_draws.push(Some(MaskDraw::new_solid_background(
                    &self.context,
                    self.render_pass,
                    target.width,
                    target.height,
                    target.pixel_format,
                    bg,
                    clip,
                )?));
            }
        }
        let mut masks = MaskDraw::glyph_batches(
            &self.context, self.render_pass, runs, clip, target.pixel_format,
        )?;
        let mut below_bg = Vec::new();
        let mut below_text = Vec::new();
        let mut above_text = Vec::new();
        below_bg.try_reserve_exact(images.len()).map_err(|_| AtResult::OutOfMemory)?;
        below_text.try_reserve_exact(images.len()).map_err(|_| AtResult::OutOfMemory)?;
        above_text.try_reserve_exact(images.len()).map_err(|_| AtResult::OutOfMemory)?;
        for (run, image) in images {
            let draw = MaskDraw::new_image(
                &self.context,
                self.render_pass,
                target.width,
                target.height,
                target.pixel_format,
                run,
                image,
                clip,
            )?;
            match run.layer {
                0 => below_bg.push(draw),
                1 => below_text.push(draw),
                _ => above_text.push(draw),
            }
        }
        self.context.readback_pass(
            target,
            self.render_pass,
            clear_color,
            masks.as_mut_slice(),
            &mut below_bg,
            &mut below_text,
            &mut above_text,
            backgrounds,
            &mut background_draws,
            full_background,
            clip,
        )
    }

    /// Allocate an exportable opaque-FD image slot target + binary semaphores.
    pub fn create_opaque_fd_slot_target(
        &self,
        width: u32,
        height: u32,
    ) -> Result<OpaqueFdSlotTarget, AtResult> {
        if width == 0 || height == 0 {
            return Err(AtResult::InvalidArgument);
        }
        if !self.context.has_ext_memory_fd
            || !self.context.has_ext_semaphore_fd
            || !self.context.has_bidirectional_binary_semaphore
            || !self.context.external_image_format_supported
            || self.context.ext_memory_fd.is_none()
            || self.context.ext_semaphore_fd.is_none()
        {
            return Err(AtResult::Unsupported);
        }
        if self.context.is_accelerated_halted() {
            return Err(AtResult::DeviceLost);
        }

        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::SAMPLED;
        let mut ext_img_info = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(self.format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut ext_img_info);

        let image = unsafe { self.context.device.create_image(&image_info, None) }
            .map_err(|_| AtResult::OutOfMemory)?;

        let mut dedicated_reqs = vk::MemoryDedicatedRequirements::default();
        let mut mem_reqs2 = vk::MemoryRequirements2::default().push_next(&mut dedicated_reqs);
        let req_info = vk::ImageMemoryRequirementsInfo2::default().image(image);
        unsafe {
            self.context
                .device
                .get_image_memory_requirements2(&req_info, &mut mem_reqs2);
        }
        let mem_reqs = mem_reqs2.memory_requirements;
        let use_dedicated = self.context.requires_dedicated_allocation
            || dedicated_reqs.requires_dedicated_allocation != 0
            || dedicated_reqs.prefers_dedicated_allocation != 0;

        let mem_type_index = match self.context.find_memory_type(
            mem_reqs.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ) {
            Ok(idx) => idx,
            Err(err) => {
                unsafe { self.context.device.destroy_image(image, None) };
                return Err(err);
            }
        };

        let mut export_alloc = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let mut dedicated_alloc = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let mut alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(mem_reqs.size)
            .memory_type_index(mem_type_index)
            .push_next(&mut export_alloc);
        if use_dedicated {
            alloc_info = alloc_info.push_next(&mut dedicated_alloc);
        }

        let image_memory = match unsafe { self.context.device.allocate_memory(&alloc_info, None) } {
            Ok(m) => m,
            Err(_) => {
                unsafe { self.context.device.destroy_image(image, None) };
                return Err(AtResult::OutOfMemory);
            }
        };

        if unsafe {
            self.context
                .device
                .bind_image_memory(image, image_memory, 0)
        }
        .is_err()
        {
            unsafe {
                self.context.device.destroy_image(image, None);
                self.context.device.free_memory(image_memory, None);
            }
            return Err(AtResult::DeviceLost);
        }

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(self.format)
            .components(vk::ComponentMapping::default())
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let image_view = match unsafe { self.context.device.create_image_view(&view_info, None) } {
            Ok(v) => v,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let attachments = [image_view];
        let fb_info = vk::FramebufferCreateInfo::default()
            .render_pass(self.external_render_pass)
            .attachments(&attachments)
            .width(width)
            .height(height)
            .layers(1);
        let framebuffer = match unsafe { self.context.device.create_framebuffer(&fb_info, None) } {
            Ok(fb) => fb,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_image_view(image_view, None);
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let mut export_sem_info = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let prod_sem_info = vk::SemaphoreCreateInfo::default().push_next(&mut export_sem_info);
        let producer_semaphore = match unsafe {
            self.context
                .device
                .create_semaphore(&prod_sem_info, None)
        } {
            Ok(s) => s,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_framebuffer(framebuffer, None);
                    self.context.device.destroy_image_view(image_view, None);
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        // The consumer semaphore is exported on the frame descriptor when bidirectional
        // binary-semaphore interop is available, so the GL consumer can signal it.
        let mut cons_export_info = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let mut cons_sem_info = vk::SemaphoreCreateInfo::default();
        if self.context.has_bidirectional_binary_semaphore {
            cons_sem_info = cons_sem_info.push_next(&mut cons_export_info);
        }
        let consumer_semaphore = match unsafe {
            self.context
                .device
                .create_semaphore(&cons_sem_info, None)
        } {
            Ok(s) => s,
            Err(_) => {
                unsafe {
                    self.context
                        .device
                        .destroy_semaphore(producer_semaphore, None);
                    self.context.device.destroy_framebuffer(framebuffer, None);
                    self.context.device.destroy_image_view(image_view, None);
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let id = self.context.next_target_id.fetch_add(1, Ordering::Relaxed);
        self.context
            .device_bytes_allocated
            .fetch_add(mem_reqs.size, Ordering::Relaxed);

        Ok(OpaqueFdSlotTarget {
            id,
            width,
            height,
            format: self.format,
            pixel_format: self.pixel_format,
            image,
            image_memory,
            image_view,
            framebuffer,
            allocation_size: mem_reqs.size,
            binding_offset: 0,
            dedicated_allocation: use_dedicated,
            producer_semaphore,
            consumer_semaphore,
            needs_reacquire: false,
            pending_consumer_sync: None,
        })
    }

    pub fn export_slot_memory_fd(&self, slot: &OpaqueFdSlotTarget) -> Result<OwnedFd, AtResult> {
        let Some(ext_mem) = self.context.ext_memory_fd.as_ref() else {
            return Err(AtResult::Unsupported);
        };
        let get_info = vk::MemoryGetFdInfoKHR::default()
            .memory(slot.image_memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let raw_fd = unsafe { ext_mem.get_memory_fd(&get_info) }.map_err(|_| AtResult::DeviceLost)?;
        if raw_fd < 0 {
            return Err(AtResult::DeviceLost);
        }
        // SAFETY: Vulkan just returned a newly allocated file descriptor owned by caller.
        let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        dup_fd_cloexec(std::os::fd::AsRawFd::as_raw_fd(&owned))
    }

    /// Allocate an exportable DMA-BUF slot target: a linear DRM-format-modifier image
    /// bound to DMA-BUF-exportable memory, with per-plane offsets and row strides.
    pub fn create_dmabuf_slot_target(
        &self,
        width: u32,
        height: u32,
    ) -> Result<DmabufSlotTarget, AtResult> {
        if width == 0 || height == 0 {
            return Err(AtResult::InvalidArgument);
        }
        if !self.context.dmabuf_supported
            || self.context.ext_memory_fd.is_none()
            || self.context.ext_image_drm_format_modifier.is_none()
        {
            return Err(AtResult::Unsupported);
        }
        if self.context.is_accelerated_halted() {
            return Err(AtResult::DeviceLost);
        }

        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::SAMPLED;
        let modifiers = discover_exportable_dmabuf_modifiers(
            &self.context.instance,
            self.context.physical_device,
            self.format,
        );
        let candidate_batches = order_dmabuf_modifier_candidates(&modifiers);
        if candidate_batches.is_empty() {
            return Err(AtResult::Unsupported);
        }
        let mut image = None;
        for batch in &candidate_batches {
            let ext_img_info = vk::ExternalMemoryImageCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let mut drm_modifier_list =
                vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(batch);
            drm_modifier_list.p_next = &ext_img_info as *const _ as *const std::ffi::c_void;
            let mut image_info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(self.format)
                .extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            image_info.p_next = &drm_modifier_list as *const _ as *const std::ffi::c_void;

            if let Ok(img) = unsafe { self.context.device.create_image(&image_info, None) } {
                image = Some(img);
                break;
            }
        }
        let image = image.ok_or(AtResult::OutOfMemory)?;

        let mut mem_reqs2 = vk::MemoryRequirements2::default();
        let mut dedicated_reqs = vk::MemoryDedicatedRequirements::default();
        mem_reqs2.p_next = &mut dedicated_reqs as *mut _ as *mut std::ffi::c_void;
        let mem_info = vk::ImageMemoryRequirementsInfo2::default().image(image);
        unsafe {
            self.context
                .device
                .get_image_memory_requirements2(&mem_info, &mut mem_reqs2);
        }
        let mem_reqs = mem_reqs2.memory_requirements;
        let use_dedicated = self.context.requires_dedicated_allocation
            || dedicated_reqs.requires_dedicated_allocation != 0
            || dedicated_reqs.prefers_dedicated_allocation != 0;
        let mem_type_index = match self.context.find_memory_type(
            mem_reqs.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ) {
            Ok(idx) => idx,
            Err(err) => {
                unsafe {
                    self.context.device.destroy_image(image, None);
                }
                return Err(err);
            }
        };

        let mut export_alloc = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut dedicated_alloc = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let mut alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(mem_reqs.size)
            .memory_type_index(mem_type_index)
            .push_next(&mut export_alloc);
        if use_dedicated {
            alloc_info = alloc_info.push_next(&mut dedicated_alloc);
        }

        let image_memory = match unsafe { self.context.device.allocate_memory(&alloc_info, None) } {
            Ok(m) => m,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_image(image, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        if unsafe {
            self.context
                .device
                .bind_image_memory(image, image_memory, 0)
        }
        .is_err()
        {
            unsafe {
                self.context.device.destroy_image(image, None);
                self.context.device.free_memory(image_memory, None);
            }
            return Err(AtResult::DeviceLost);
        }

        let drm_format_modifier = {
            let ext = self.context.ext_image_drm_format_modifier.as_ref().unwrap();
            let mut props = vk::ImageDrmFormatModifierPropertiesEXT::default();
            if unsafe { ext.get_image_drm_format_modifier_properties(image, &mut props) }.is_err()
            {
                unsafe {
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::Unsupported);
            }
            props.drm_format_modifier
        };

        // Single-plane RGBA8/BGRA8 with DRM_FORMAT_MODIFIER_EXT queries MEMORY_PLANE_0_EXT.
        let subresource = vk::ImageSubresource::default()
            .aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT)
            .mip_level(0)
            .array_layer(0);
        let plane_layout =
            unsafe { self.context.device.get_image_subresource_layout(image, subresource) };

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(self.format)
            .components(vk::ComponentMapping::default())
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let image_view = match unsafe { self.context.device.create_image_view(&view_info, None) } {
            Ok(v) => v,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let attachments = [image_view];
        let fb_info = vk::FramebufferCreateInfo::default()
            .render_pass(self.external_render_pass)
            .attachments(&attachments)
            .width(width)
            .height(height)
            .layers(1);
        let framebuffer = match unsafe { self.context.device.create_framebuffer(&fb_info, None) } {
            Ok(fb) => fb,
            Err(_) => {
                unsafe {
                    self.context.device.destroy_image_view(image_view, None);
                    self.context.device.destroy_image(image, None);
                    self.context.device.free_memory(image_memory, None);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let consumer_semaphore = if self.context.ext_semaphore_fd.is_some() {
            let sem_info = vk::SemaphoreCreateInfo::default();
            match unsafe { self.context.device.create_semaphore(&sem_info, None) } {
                Ok(s) => s,
                Err(_) => {
                    unsafe {
                        self.context.device.destroy_framebuffer(framebuffer, None);
                        self.context.device.destroy_image_view(image_view, None);
                        self.context.device.destroy_image(image, None);
                        self.context.device.free_memory(image_memory, None);
                    }
                    return Err(AtResult::OutOfMemory);
                }
            }
        } else {
            vk::Semaphore::null()
        };

        let id = self.context.next_target_id.fetch_add(1, Ordering::Relaxed);
        self.context
            .device_bytes_allocated
            .fetch_add(mem_reqs.size, Ordering::Relaxed);
        let fourcc = pixel_format_to_drm_fourcc(self.pixel_format)?;

        Ok(DmabufSlotTarget {
            id,
            width,
            height,
            format: self.format,
            pixel_format: self.pixel_format,
            image,
            image_memory,
            image_view,
            framebuffer,
            allocation_size: mem_reqs.size,
            drm_format_modifier,
            plane_count: 1,
            plane_offsets: [plane_layout.offset, 0, 0, 0],
            plane_strides: [plane_layout.row_pitch, 0, 0, 0],
            fourcc,
            consumer_semaphore,
            needs_reacquire: false,
            pending_consumer_sync: None,
        })
    }

    pub fn export_dmabuf_memory_fd(&self, slot: &DmabufSlotTarget) -> Result<OwnedFd, AtResult> {
        let Some(ext_mem) = self.context.ext_memory_fd.as_ref() else {
            return Err(AtResult::Unsupported);
        };
        let get_info = vk::MemoryGetFdInfoKHR::default()
            .memory(slot.image_memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let raw_fd = unsafe { ext_mem.get_memory_fd(&get_info) }.map_err(|_| AtResult::DeviceLost)?;
        if raw_fd < 0 {
            return Err(AtResult::DeviceLost);
        }
        // SAFETY: Vulkan just returned a newly allocated file descriptor owned by caller.
        let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        dup_fd_cloexec(std::os::fd::AsRawFd::as_raw_fd(&owned))
    }

    /// Export a binary semaphore as an fd of the requested handle type.
    pub fn export_semaphore_fd(
        &self,
        semaphore: vk::Semaphore,
        handle_type: vk::ExternalSemaphoreHandleTypeFlags,
    ) -> Result<OwnedFd, AtResult> {
        let Some(ext_sem) = self.context.ext_semaphore_fd.as_ref() else {
            return Err(AtResult::Unsupported);
        };
        let get_info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(semaphore)
            .handle_type(handle_type);
        let raw_fd = unsafe { ext_sem.get_semaphore_fd(&get_info) }.map_err(|_| AtResult::DeviceLost)?;
        if raw_fd < 0 {
            return Err(AtResult::DeviceLost);
        }
        // SAFETY: Vulkan just returned a newly allocated file descriptor owned by caller.
        let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        dup_fd_cloexec(std::os::fd::AsRawFd::as_raw_fd(&owned))
    }

    fn import_consumer_sync_semaphore(
        &self,
        pending_sync: Option<(AtSyncHandleKind, OwnedFd)>,
        consumer_semaphore: vk::Semaphore,
        cmd: vk::CommandBuffer,
    ) -> Result<(Vec<vk::Semaphore>, Vec<vk::PipelineStageFlags>), AtResult> {
        let mut wait_semaphores = Vec::new();
        let mut wait_stages = Vec::new();
        if let Some((sync_kind, sync_fd)) = pending_sync {
            let handle_type = match sync_kind {
                AtSyncHandleKind::OpaqueBinarySemaphoreFd => {
                    Some(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD)
                }
                AtSyncHandleKind::SyncFileFd => {
                    Some(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
                }
                _ => None,
            };
            if let (Some(handle_type), Some(ext_sem)) =
                (handle_type, self.context.ext_semaphore_fd.as_ref())
            {
                if consumer_semaphore != vk::Semaphore::null() {
                    let raw_fd = sync_fd.into_raw_fd();
                    let import_info = vk::ImportSemaphoreFdInfoKHR::default()
                        .semaphore(consumer_semaphore)
                        .handle_type(handle_type)
                        .flags(vk::SemaphoreImportFlags::TEMPORARY)
                        .fd(raw_fd);
                    if unsafe { ext_sem.import_semaphore_fd(&import_info) }.is_err() {
                        let _ = unsafe { OwnedFd::from_raw_fd(raw_fd) };
                        unsafe {
                            self.context
                                .device
                                .free_command_buffers(self.context.command_pool, &[cmd]);
                        }
                        return Err(AtResult::DeviceLost);
                    }
                    wait_semaphores.push(consumer_semaphore);
                    wait_stages.push(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT);
                } else {
                    drop(sync_fd);
                }
            } else {
                drop(sync_fd);
            }
        }
        Ok((wait_semaphores, wait_stages))
    }

    pub fn render_to_opaque_fd_slot(
        &self,
        slot: &mut OpaqueFdSlotTarget,
        clear_color: u32,
        backgrounds: &[AtBgRect],
        full_background: Option<usize>,
        runs: &[(&AtTextRun, &StoredGlyph)],
        images: &[(&AtImageRun, &StoredImage)],
        clip: AtRect,
    ) -> Result<Option<OwnedFd>, AtResult> {
        self.validate_layer_payload(slot.width, slot.height, runs, images)?;
        self.context.reap_submissions();
        if self.context.is_accelerated_halted() {
            return Err(AtResult::DeviceLost);
        }
        {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.try_begin_submission()?;
        }
        let Some(ext_sem) = self.context.ext_semaphore_fd.as_ref() else {
            return Err(AtResult::Unsupported);
        };

        let mut background_draws = Vec::new();
        background_draws
            .try_reserve_exact(backgrounds.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        for (index, bg) in backgrounds.iter().enumerate() {
            let a = bg.color_rgba.to_ne_bytes()[3];
            if Some(index) == full_background || a == 0 || a == 255 {
                background_draws.push(None);
            } else {
                background_draws.push(Some(MaskDraw::new_solid_background(
                    &self.context,
                    self.external_render_pass,
                    slot.width,
                    slot.height,
                    slot.pixel_format,
                    bg,
                    clip,
                )?));
            }
        }
        let mut masks = MaskDraw::glyph_batches(
            &self.context, self.external_render_pass, runs, clip, slot.pixel_format,
        )?;
        let mut below_bg = Vec::new();
        let mut below_text = Vec::new();
        let mut above_text = Vec::new();
        below_bg
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        below_text
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        above_text
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        for (run, image) in images {
            let draw = MaskDraw::new_image(
                &self.context,
                self.external_render_pass,
                slot.width,
                slot.height,
                slot.pixel_format,
                run,
                image,
                clip,
            )?;
            match run.layer {
                0 => below_bg.push(draw),
                1 => below_text.push(draw),
                _ => above_text.push(draw),
            }
        }

        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.context.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd = unsafe { self.context.device.allocate_command_buffers(&alloc_info) }
            .map_err(|_| AtResult::OutOfMemory)?[0];
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        if unsafe { self.context.device.begin_command_buffer(cmd, &begin_info) }.is_err() {
            unsafe {
                self.context
                    .device
                    .free_command_buffers(self.context.command_pool, &[cmd]);
            }
            return Err(AtResult::DeviceLost);
        }

        unsafe {
            if slot.needs_reacquire {
                let acquire_barrier = vk::ImageMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::empty())
                    .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .dst_queue_family_index(self.context.queue_family_index)
                    .image(slot.image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    });
                self.context.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[acquire_barrier],
                );
            }

            let clear_val = clear_color_from_u32(clear_color, slot.pixel_format);
            let clear_values = [vk::ClearValue { color: clear_val }];
            let rp_begin = vk::RenderPassBeginInfo::default()
                .render_pass(self.external_render_pass)
                .framebuffer(slot.framebuffer)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: slot.width,
                        height: slot.height,
                    },
                })
                .clear_values(&clear_values);
            self.context
                .device
                .cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);
            for image in &below_bg {
                image.record_dims(cmd, slot.width, slot.height);
            }
            for (index, bg) in backgrounds.iter().enumerate() {
                if Some(index) == full_background || bg.color_rgba.to_ne_bytes()[3] == 0 {
                    continue;
                }
                if let Some(draw) = background_draws.get(index).and_then(Option::as_ref) {
                    draw.record_dims(cmd, slot.width, slot.height);
                    continue;
                }
                let x0 = i64::from(bg.rect.x).max(i64::from(clip.x)).max(0);
                let y0 = i64::from(bg.rect.y).max(i64::from(clip.y)).max(0);
                let x1 = (i64::from(bg.rect.x) + i64::from(bg.rect.width))
                    .min(i64::from(clip.x) + i64::from(clip.width))
                    .min(i64::from(slot.width));
                let y1 = (i64::from(bg.rect.y) + i64::from(bg.rect.height))
                    .min(i64::from(clip.y) + i64::from(clip.height))
                    .min(i64::from(slot.height));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let attachment = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .color_attachment(0)
                    .clear_value(vk::ClearValue {
                        color: clear_color_from_u32(bg.color_rgba, slot.pixel_format),
                    });
                let rect = vk::ClearRect::default()
                    .rect(vk::Rect2D {
                        offset: vk::Offset2D {
                            x: x0 as i32,
                            y: y0 as i32,
                        },
                        extent: vk::Extent2D {
                            width: (x1 - x0) as u32,
                            height: (y1 - y0) as u32,
                        },
                    })
                    .base_array_layer(0)
                    .layer_count(1);
                self.context
                    .device
                    .cmd_clear_attachments(cmd, &[attachment], &[rect]);
            }
            for image in &below_text {
                image.record_dims(cmd, slot.width, slot.height);
            }
            for mask in &masks {
                mask.record_dims(cmd, slot.width, slot.height);
            }
            for image in &above_text {
                image.record_dims(cmd, slot.width, slot.height);
            }
            self.context.device.cmd_end_render_pass(cmd);

            let release_barrier = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::empty())
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_queue_family_index(self.context.queue_family_index)
                .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .image(slot.image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            self.context.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[release_barrier],
            );

            if self.context.device.end_command_buffer(cmd).is_err() {
                self.context
                    .device
                    .free_command_buffers(self.context.command_pool, &[cmd]);
                return Err(AtResult::DeviceLost);
            }
        }

        let (wait_semaphores, wait_stages) = self.import_consumer_sync_semaphore(
            slot.pending_consumer_sync.take(),
            slot.consumer_semaphore,
            cmd,
        )?;

        let fence = match unsafe {
            self.context
                .device
                .create_fence(&vk::FenceCreateInfo::default(), None)
        } {
            Ok(f) => f,
            Err(_) => {
                unsafe {
                    self.context
                        .device
                        .free_command_buffers(self.context.command_pool, &[cmd]);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let mut submitted_draws = Vec::new();
        let mut draw_bytes = 0u64;
        for (h, bytes) in background_draws
            .iter_mut()
            .flatten()
            .filter_map(|d| d.take_handles())
            .chain(below_bg.iter_mut().filter_map(|d| d.take_handles()))
            .chain(below_text.iter_mut().filter_map(|d| d.take_handles()))
            .chain(masks.iter_mut().filter_map(|d| d.take_handles()))
            .chain(above_text.iter_mut().filter_map(|d| d.take_handles()))
        {
            draw_bytes = draw_bytes.saturating_add(bytes);
            submitted_draws.push(h);
        }

        let cmds = [cmd];
        let signal_sems = [slot.producer_semaphore];
        let submit_info = vk::SubmitInfo::default()
            .wait_semaphores(&wait_semaphores)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(&cmds)
            .signal_semaphores(&signal_sems);

        let submit_res = unsafe {
            self.context
                .device
                .queue_submit(self.context.queue, &[submit_info], fence)
        };
        if let Err(err) = submit_res {
            let reason = if err == vk::Result::ERROR_DEVICE_LOST {
                QuarantineReason::DeviceLost
            } else {
                QuarantineReason::SubmitError
            };
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.quarantine(QuarantinedBatch {
                fence,
                cmd,
                command_pool: self.context.command_pool,
                draws: submitted_draws,
                extra_buffers: Vec::new(),
                extra_images: Vec::new(),
                extra_semaphores: Vec::new(),
                referenced_target_id: Some(slot.id),
                bytes: draw_bytes,
                reason,
            });
            return Err(if reason == QuarantineReason::DeviceLost {
                AtResult::DeviceLost
            } else {
                AtResult::NotReady
            });
        }

        let batch = QuarantinedBatch {
            fence,
            cmd,
            command_pool: self.context.command_pool,
            draws: submitted_draws,
            extra_buffers: Vec::new(),
            extra_images: Vec::new(),
            extra_semaphores: Vec::new(),
            referenced_target_id: Some(slot.id),
            bytes: draw_bytes,
            reason: QuarantineReason::WaitTimeout,
        };
        {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.in_flight.push(batch);
        }

        let sem_get_info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(slot.producer_semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let prod_fd = unsafe { ext_sem.get_semaphore_fd(&sem_get_info) }
            .map_err(|_| AtResult::DeviceLost)?;
        slot.needs_reacquire = true;
        if prod_fd >= 0 {
            let owned = unsafe { OwnedFd::from_raw_fd(prod_fd) };
            Ok(Some(owned))
        } else {
            Ok(None)
        }
    }

    /// Destroy an allocated offscreen target safely, deferring to quarantine if still in flight.
    pub fn destroy_target(&self, target: &mut OffscreenTarget) {
        self.context.reap_submissions();
        let attached = {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let target_bytes = target.device_alloc_bytes.saturating_add(target.host_alloc_bytes);
            if let Some(batch) = state
                .in_flight
                .iter_mut()
                .rev()
                .find(|b| b.referenced_target_id == Some(target.id))
            {
                batch.extra_images.push((
                    target.image,
                    target.image_memory,
                    target.image_view,
                    target.framebuffer,
                ));
                batch
                    .extra_buffers
                    .push((target.host_buffer, target.host_memory));
                batch.bytes = batch.bytes.saturating_add(target_bytes);
                target.image = vk::Image::null();
                target.image_memory = vk::DeviceMemory::null();
                target.image_view = vk::ImageView::null();
                target.framebuffer = vk::Framebuffer::null();
                target.host_buffer = vk::Buffer::null();
                target.host_memory = vk::DeviceMemory::null();
                true
            } else if state.quarantine.attach_orphaned_target(
                target.id,
                target.image,
                target.image_memory,
                target.image_view,
                target.framebuffer,
                target.host_buffer,
                target.host_memory,
                target_bytes,
            ) {
                target.image = vk::Image::null();
                target.image_memory = vk::DeviceMemory::null();
                target.image_view = vk::ImageView::null();
                target.framebuffer = vk::Framebuffer::null();
                target.host_buffer = vk::Buffer::null();
                target.host_memory = vk::DeviceMemory::null();
                true
            } else {
                false
            }
        };
        if !attached {
            unsafe {
                target.destroy(&self.context.device);
            }
        }
        self.context
            .device_bytes_allocated
            .fetch_sub(target.device_alloc_bytes, Ordering::Relaxed);
        self.context
            .host_bytes_allocated
            .fetch_sub(target.host_alloc_bytes, Ordering::Relaxed);
        target.device_alloc_bytes = 0;
        target.host_alloc_bytes = 0;
    }

    pub fn destroy_opaque_fd_slot_target(&self, slot: &mut OpaqueFdSlotTarget) {
        self.context.reap_submissions();
        let attached = {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(batch) = state
                .in_flight
                .iter_mut()
                .rev()
                .find(|b| b.referenced_target_id == Some(slot.id))
            {
                batch.extra_images.push((
                    slot.image,
                    slot.image_memory,
                    slot.image_view,
                    slot.framebuffer,
                ));
                batch.extra_semaphores.push(slot.producer_semaphore);
                batch.extra_semaphores.push(slot.consumer_semaphore);
                batch.bytes = batch.bytes.saturating_add(slot.allocation_size);
                slot.image = vk::Image::null();
                slot.image_memory = vk::DeviceMemory::null();
                slot.image_view = vk::ImageView::null();
                slot.framebuffer = vk::Framebuffer::null();
                slot.producer_semaphore = vk::Semaphore::null();
                slot.consumer_semaphore = vk::Semaphore::null();
                slot.pending_consumer_sync = None;
                true
            } else if let Some(batch) = state
                .quarantine
                .batches
                .iter_mut()
                .rev()
                .find(|b| b.referenced_target_id == Some(slot.id))
            {
                batch.extra_images.push((
                    slot.image,
                    slot.image_memory,
                    slot.image_view,
                    slot.framebuffer,
                ));
                batch.extra_semaphores.push(slot.producer_semaphore);
                batch.extra_semaphores.push(slot.consumer_semaphore);
                batch.bytes = batch.bytes.saturating_add(slot.allocation_size);
                state.quarantine.quarantined_bytes = state
                    .quarantine
                    .quarantined_bytes
                    .saturating_add(slot.allocation_size);
                slot.image = vk::Image::null();
                slot.image_memory = vk::DeviceMemory::null();
                slot.image_view = vk::ImageView::null();
                slot.framebuffer = vk::Framebuffer::null();
                slot.producer_semaphore = vk::Semaphore::null();
                slot.consumer_semaphore = vk::Semaphore::null();
                slot.pending_consumer_sync = None;
                true
            } else {
                false
            }
        };
        if !attached {
            unsafe {
                slot.destroy(&self.context.device);
            }
        }
        self.context
            .device_bytes_allocated
            .fetch_sub(slot.allocation_size, Ordering::Relaxed);
        slot.allocation_size = 0;
    }

    /// Render a full frame into a DMA-BUF slot target and wait synchronously so the
    /// exported plane FDs are safe to hand to an external consumer without a sync fd.
    pub fn render_to_dmabuf_slot(
        &self,
        slot: &mut DmabufSlotTarget,
        clear_color: u32,
        backgrounds: &[AtBgRect],
        full_background: Option<usize>,
        runs: &[(&AtTextRun, &StoredGlyph)],
        images: &[(&AtImageRun, &StoredImage)],
        clip: AtRect,
    ) -> Result<(), AtResult> {
        self.validate_layer_payload(slot.width, slot.height, runs, images)?;
        self.context.reap_submissions();
        if self.context.is_accelerated_halted() {
            return Err(AtResult::DeviceLost);
        }
        {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.try_begin_submission()?;
        }

        let mut background_draws = Vec::new();
        background_draws
            .try_reserve_exact(backgrounds.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        for (index, bg) in backgrounds.iter().enumerate() {
            let a = bg.color_rgba.to_ne_bytes()[3];
            if Some(index) == full_background || a == 0 || a == 255 {
                background_draws.push(None);
            } else {
                background_draws.push(Some(MaskDraw::new_solid_background(
                    &self.context,
                    self.external_render_pass,
                    slot.width,
                    slot.height,
                    slot.pixel_format,
                    bg,
                    clip,
                )?));
            }
        }
        let mut masks = MaskDraw::glyph_batches(
            &self.context, self.external_render_pass, runs, clip, slot.pixel_format,
        )?;
        let mut below_bg = Vec::new();
        let mut below_text = Vec::new();
        let mut above_text = Vec::new();
        below_bg
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        below_text
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        above_text
            .try_reserve_exact(images.len())
            .map_err(|_| AtResult::OutOfMemory)?;
        for (run, image) in images {
            let draw = MaskDraw::new_image(
                &self.context,
                self.external_render_pass,
                slot.width,
                slot.height,
                slot.pixel_format,
                run,
                image,
                clip,
            )?;
            match run.layer {
                0 => below_bg.push(draw),
                1 => below_text.push(draw),
                _ => above_text.push(draw),
            }
        }

        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.context.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd = unsafe { self.context.device.allocate_command_buffers(&alloc_info) }
            .map_err(|_| AtResult::OutOfMemory)?[0];
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        if unsafe { self.context.device.begin_command_buffer(cmd, &begin_info) }.is_err() {
            unsafe {
                self.context
                    .device
                    .free_command_buffers(self.context.command_pool, &[cmd]);
            }
            return Err(AtResult::DeviceLost);
        }

        unsafe {
            if slot.needs_reacquire {
                let acquire_barrier = vk::ImageMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::empty())
                    .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .dst_queue_family_index(self.context.queue_family_index)
                    .image(slot.image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    });
                self.context.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[acquire_barrier],
                );
            }

            let clear_val = clear_color_from_u32(clear_color, slot.pixel_format);
            let clear_values = [vk::ClearValue { color: clear_val }];
            let rp_begin = vk::RenderPassBeginInfo::default()
                .render_pass(self.external_render_pass)
                .framebuffer(slot.framebuffer)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: slot.width,
                        height: slot.height,
                    },
                })
                .clear_values(&clear_values);
            self.context
                .device
                .cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);
            for image in &below_bg {
                image.record_dims(cmd, slot.width, slot.height);
            }
            for (index, bg) in backgrounds.iter().enumerate() {
                if Some(index) == full_background || bg.color_rgba.to_ne_bytes()[3] == 0 {
                    continue;
                }
                if let Some(draw) = background_draws.get(index).and_then(Option::as_ref) {
                    draw.record_dims(cmd, slot.width, slot.height);
                    continue;
                }
                let x0 = i64::from(bg.rect.x).max(i64::from(clip.x)).max(0);
                let y0 = i64::from(bg.rect.y).max(i64::from(clip.y)).max(0);
                let x1 = (i64::from(bg.rect.x) + i64::from(bg.rect.width))
                    .min(i64::from(clip.x) + i64::from(clip.width))
                    .min(i64::from(slot.width));
                let y1 = (i64::from(bg.rect.y) + i64::from(bg.rect.height))
                    .min(i64::from(clip.y) + i64::from(clip.height))
                    .min(i64::from(slot.height));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let attachment = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .color_attachment(0)
                    .clear_value(vk::ClearValue {
                        color: clear_color_from_u32(bg.color_rgba, slot.pixel_format),
                    });
                let rect = vk::ClearRect::default()
                    .rect(vk::Rect2D {
                        offset: vk::Offset2D {
                            x: x0 as i32,
                            y: y0 as i32,
                        },
                        extent: vk::Extent2D {
                            width: (x1 - x0) as u32,
                            height: (y1 - y0) as u32,
                        },
                    })
                    .base_array_layer(0)
                    .layer_count(1);
                self.context
                    .device
                    .cmd_clear_attachments(cmd, &[attachment], &[rect]);
            }
            for image in &below_text {
                image.record_dims(cmd, slot.width, slot.height);
            }
            for mask in &masks {
                mask.record_dims(cmd, slot.width, slot.height);
            }
            for image in &above_text {
                image.record_dims(cmd, slot.width, slot.height);
            }
            self.context.device.cmd_end_render_pass(cmd);

            let release_barrier = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::empty())
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_queue_family_index(self.context.queue_family_index)
                .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .image(slot.image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            self.context.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[release_barrier],
            );

            if self.context.device.end_command_buffer(cmd).is_err() {
                self.context
                    .device
                    .free_command_buffers(self.context.command_pool, &[cmd]);
                return Err(AtResult::DeviceLost);
            }
        }

        let (wait_semaphores, wait_stages) = self.import_consumer_sync_semaphore(
            slot.pending_consumer_sync.take(),
            slot.consumer_semaphore,
            cmd,
        )?;

        let fence = match unsafe {
            self.context
                .device
                .create_fence(&vk::FenceCreateInfo::default(), None)
        } {
            Ok(f) => f,
            Err(_) => {
                unsafe {
                    self.context
                        .device
                        .free_command_buffers(self.context.command_pool, &[cmd]);
                }
                return Err(AtResult::OutOfMemory);
            }
        };

        let mut submitted_draws = Vec::new();
        let mut draw_bytes = 0u64;
        for (h, bytes) in background_draws
            .iter_mut()
            .flatten()
            .filter_map(|d| d.take_handles())
            .chain(below_bg.iter_mut().filter_map(|d| d.take_handles()))
            .chain(below_text.iter_mut().filter_map(|d| d.take_handles()))
            .chain(masks.iter_mut().filter_map(|d| d.take_handles()))
            .chain(above_text.iter_mut().filter_map(|d| d.take_handles()))
        {
            draw_bytes = draw_bytes.saturating_add(bytes);
            submitted_draws.push(h);
        }

        let cmds = [cmd];
        let submit_info = vk::SubmitInfo::default()
            .wait_semaphores(&wait_semaphores)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(&cmds);
        let submit_res = unsafe {
            self.context
                .device
                .queue_submit(self.context.queue, &[submit_info], fence)
        };
        if let Err(err) = submit_res {
            let reason = if err == vk::Result::ERROR_DEVICE_LOST {
                QuarantineReason::DeviceLost
            } else {
                QuarantineReason::SubmitError
            };
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.quarantine(QuarantinedBatch {
                fence,
                cmd,
                command_pool: self.context.command_pool,
                draws: submitted_draws,
                extra_buffers: Vec::new(),
                extra_images: Vec::new(),
                extra_semaphores: Vec::new(),
                referenced_target_id: Some(slot.id),
                bytes: draw_bytes,
                reason,
            });
            return Err(if reason == QuarantineReason::DeviceLost {
                AtResult::DeviceLost
            } else {
                AtResult::NotReady
            });
        }

        let wait_res = unsafe {
            self.context
                .device
                .wait_for_fences(&[fence], true, self.context.fence_wait_timeout_ns)
        };
        if let Err(err) = wait_res {
            let reason = if err == vk::Result::TIMEOUT {
                QuarantineReason::WaitTimeout
            } else {
                QuarantineReason::DeviceLost
            };
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.quarantine(QuarantinedBatch {
                fence,
                cmd,
                command_pool: self.context.command_pool,
                draws: submitted_draws,
                extra_buffers: Vec::new(),
                extra_images: Vec::new(),
                extra_semaphores: Vec::new(),
                referenced_target_id: Some(slot.id),
                bytes: draw_bytes,
                reason,
            });
            return Err(if reason == QuarantineReason::WaitTimeout {
                AtResult::NotReady
            } else {
                AtResult::DeviceLost
            });
        }

        unsafe {
            for mut draw in submitted_draws {
                draw.destroy(&self.context.device);
            }
            self.context.device.destroy_fence(fence, None);
            self.context
                .device
                .free_command_buffers(self.context.command_pool, &[cmd]);
        }
        {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.quarantine.record_retired();
        }
        self.context
            .gpu_copy_bytes
            .fetch_add(draw_bytes, Ordering::Relaxed);
        slot.needs_reacquire = true;
        Ok(())
    }

    pub fn destroy_dmabuf_slot_target(&self, slot: &mut DmabufSlotTarget) {
        self.context.reap_submissions();
        let attached = {
            let mut state = self
                .context
                .submission_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(batch) = state
                .in_flight
                .iter_mut()
                .rev()
                .find(|b| b.referenced_target_id == Some(slot.id))
            {
                batch.extra_images.push((
                    slot.image,
                    slot.image_memory,
                    slot.image_view,
                    slot.framebuffer,
                ));
                if slot.consumer_semaphore != vk::Semaphore::null() {
                    batch.extra_semaphores.push(slot.consumer_semaphore);
                }
                batch.bytes = batch.bytes.saturating_add(slot.allocation_size);
                slot.image = vk::Image::null();
                slot.image_memory = vk::DeviceMemory::null();
                slot.image_view = vk::ImageView::null();
                slot.framebuffer = vk::Framebuffer::null();
                slot.consumer_semaphore = vk::Semaphore::null();
                slot.pending_consumer_sync = None;
                true
            } else if let Some(batch) = state
                .quarantine
                .batches
                .iter_mut()
                .rev()
                .find(|b| b.referenced_target_id == Some(slot.id))
            {
                batch.extra_images.push((
                    slot.image,
                    slot.image_memory,
                    slot.image_view,
                    slot.framebuffer,
                ));
                if slot.consumer_semaphore != vk::Semaphore::null() {
                    batch.extra_semaphores.push(slot.consumer_semaphore);
                }
                batch.bytes = batch.bytes.saturating_add(slot.allocation_size);
                state.quarantine.quarantined_bytes = state
                    .quarantine
                    .quarantined_bytes
                    .saturating_add(slot.allocation_size);
                slot.image = vk::Image::null();
                slot.image_memory = vk::DeviceMemory::null();
                slot.image_view = vk::ImageView::null();
                slot.framebuffer = vk::Framebuffer::null();
                slot.consumer_semaphore = vk::Semaphore::null();
                slot.pending_consumer_sync = None;
                true
            } else {
                false
            }
        };
        if !attached {
            unsafe {
                slot.destroy(&self.context.device);
            }
        }
        self.context
            .device_bytes_allocated
            .fetch_sub(slot.allocation_size, Ordering::Relaxed);
        slot.allocation_size = 0;
    }
}

impl Drop for VulkanPipelineFoundation {
    fn drop(&mut self) {
        unsafe {
            if self.external_render_pass != vk::RenderPass::null() {
                self.context
                    .device
                    .destroy_render_pass(self.external_render_pass, None);
                self.external_render_pass = vk::RenderPass::null();
            }
            if self.render_pass != vk::RenderPass::null() {
                self.context
                    .device
                    .destroy_render_pass(self.render_pass, None);
                self.render_pass = vk::RenderPass::null();
            }
        }
    }
}
