# DMA-BUF-independent GPU interoperability bridge: component and execution plan

## 1. Status, scope and evidence boundary

This is follow-on decomposition and eventual extraction work, not an implemented bridge. All gates
below are **OPEN**. The [canonical transport contract][s1], [ABI contract][s2], [lifetime contract][s3],
[failure policy][s4], [acceptance stages][s5] and [migration constraints][s6] remain normative.
This document adds ownership boundaries, dependencies and handoff artifacts, not duplicate C structs.

The supplied t420-only result used GTX750 / NVIDIA 550.163.01, matching actual GL/Vulkan device UUIDs,
and device-local optimal RGBA8 memory exported as OPAQUE_FD. GL memory import plus semaphore-FD wait
reached `GdkGLTextureBuilder`; one diagnostic download verified 256 pixels and one release callback.
OPAQUE_FD is not DMA_BUF. This proves neither repeated slot reuse nor resize, last-consumer completion,
end-to-end compositor zero-copy or performance. The temporary probe is not a shipped test command.

Current [C ABI][cabi] is version 1, and production export is memory frames only. [Surface][surface]
has a maximum three-slot memory pool, a 64 MiB pixel-frame cap and one Vulkan target. The submitted
resource lifetime failure after a failed Vulkan wait remains an AT05 prerequisite, not a solved issue.

The accelerated boundary is **the same allocation backing Vulkan output and the imported GL texture**,
with zero steady-state output-frame pixel CPU readbacks/uploads. CPU metadata work and FD syscalls
are allowed. Original glyph/image uploads feed content rendering and are a distinct cost; GPU-side
copies must be counted separately. Zero CPU transfers here does not mean whole-compositor zero-copy.
The fast path must not require GBM, DRM PRIME or DMA-BUF fourcc/modifier negotiation; this says nothing
about opaque internal driver dependencies. Memory fallback stays separate and is never called zero-copy.

Non-goals: a second VT parser, font/shaping engine or Kitty semantics; a Vulkan swapchain/window
framework; driver modifications; identity/cutover completion; new runtime defaults. Ghostty retains
terminal semantics and Rust stays offscreen. Tests may skip absent hardware with an explicit reason;
software rendering cannot masquerade as a hardware pass. This docs-only change alters no ABI, storage,
session/config format, dependencies or runtime selection.

## 2. Boundary and thread map

```text
CONTROL: GTK/context owner -- CapabilityOffer --> narrow negotiated contract
         Rust producer     <-- SelectedRoute --- (metadata, identities, owned handles)
DATA:    Rust render owner: terminal-prepared draws -> Vulkan output allocation
                  | AllocationExport + FrameLease + ProducerReady
                  v
         bounded latest-frame mailbox (no pixel copying; cancellation retains obligations)
                  v
         GTK GL/context owner: memory/semaphore importer -> GL texture + producer wait
                  | cross-context readiness, validated builder sync contract
                  v
         GDK/GSK-owned rendering: texture sampling -> final consumer GPU use
                  | ConsumerDone proof, then reverse signal
                  v
         completion broker -> Vulkan wait/acquire -> reusable slot
         lease release ------^ separate predicate; either event may arrive first
```

GL calls/deletion run with the correct GTK-owned context current. GDK/GSK execution is not assumed
to occur on that importing thread/context. Notifications from arbitrary threads enqueue work; they
do not call renderer handle destructors. No XID, GTK pointer or raw GL context/name enters Rust ABI.
Reusable transport/lease policy is separate from Vulkan and GL/GTK API glue; terminal semantics stay
outside that core. The diagram specifies required ordering, not an available GSK completion API.

## 3. Component contracts and landing zones

Names below are proposed logical types, **not public declarations**. The public [C header][cabi],
[Rust ABI mirror][rabi] and [Zig mirror][zabi] must implement one reviewed contract. Preserve ABI 1;
choose an opt-in size/version-checked extension or coordinated new version before source changes.
Never overload a DMA-BUF enum/plane or append opaque fields to an old peer's frame storage.

Existing landing zones: [Rust entry points][entry], [Surface][surface], [Vulkan backend][vk],
[GTK render surface][gtk], [Zig frame handoff][frame], and the [maintained Ghostty patch][patch].
Vendor paths describe materialized code; durable changes must survive [patch manifest][manifest]
staging. Component names do not mandate thirteen new files. A small local transport-policy module
and dedicated hardware fixture are **proposed**, not present; decide their filenames at task handoff.
Extend [ABI][abi-tests], [thread][thread-tests], [Vulkan][vk-tests] and [GTK][gtk-tests] suites.

### B01 — Device and context capability matching

- Responsibility: actual-context UUID, API/function, exact format/usage/tiling and semaphore probes;
  excludes renderer-brand heuristics and global driver changes.
- Contract: `ContextFacts + ImageRequirements -> CapabilityOffer | Unsupported(reason)`.
- Owner/lifetime: GTK context owner plus Rust device owner; offer expires on context/device change.
- Landing/dependencies: [GTK][gtk], [Vulkan][vk]; no bridge predecessor, B13 supplies probe fixtures.
- Done/tests: wrong/unverifiable UUID, missing functions and production usage rejected; asymmetric
  import probe records exact device, format, dedicated-only support and context/share-group generation.

### B02 — Negotiated descriptor and ABI validation

- Responsibility: bounded schema, arithmetic, feature acceptance and old-peer compatibility;
  excludes public platform pointers and duplicated struct specifications here.
- Contract: `CapabilityOffer + PeerVersion -> AcceptedContract`; validate `AllocationExport/FrameLease`.
- Owner/lifetime: handshake on owners before publication; immutable negotiated values per generation.
- Landing/dependencies: [C][cabi], [Rust ABI][rabi], [Zig][zabi], [entry points][entry]; depends B01.
- Done/tests: C/Rust/Zig layout agreement; reject malformed/truncated descriptors and bad arithmetic.
  Unsupported capabilities or old consumers negotiate memory; no opaque frame without acceptance.

### B03 — Exportable Vulkan allocation backend

- Responsibility: lazy per-slot device-local image/memory, queried padded size and export properties;
  excludes frame scheduling, content rendering policy and eager fallback readback allocation.
- Contract: `AcceptedContract + SlotKey + Budget -> AllocationExport | AllocationError`.
- Owner/lifetime: Rust device owner; shared device/allocation state outlives every import and lease.
- Landing/dependencies: [Vulkan][vk], [Surface][surface]; depends B01/B02 and AT05 closure.
- Done/tests: exact optimal tiling/format, binding alignment and dedicated requirements; export once
  per slot/context generation where supported, bounded allocation failure without invalidating leases.

### B04 — Producer submission and external synchronization

- Responsibility: release-to-EXTERNAL, producer readiness, reverse wait/acquire and binary cycles;
  excludes consumer-completion inference or masking timeout as device loss.
- Contract: `SlotKey + RenderedOutput -> ProducerReady`; `ConsumerDone -> Reacquired`.
- Owner/lifetime: render owner; submission retains command, image, memory and sync resources.
- Landing/dependencies: [Vulkan][vk]; depends B03/B09 and AT05; initial CPU wait bounded off GTK.
- Done/tests: failures after submission retain resources, delayed producer and dropped frames resolve
  each signal/wait once; no re-signal of an outstanding binary payload or premature reacquisition.

### B05 — Owned FD transfer ledger

- Responsibility: separate memory/semaphore ownership and partial-import rollback; excludes treating
  an FD close as Vulkan allocation retirement or conflating OPAQUE_FD with sync-file fences.
- Contract: `OwnedFd -> Imported(consumed) | Failed(still_owned)` for each individual API import.
- Owner/lifetime: sender until transfer, importer until API consumes; ledger survives partial failure.
- Landing/dependencies: [Zig ABI adapter][zabi], [GTK][gtk], [Vulkan export][vk]; depends B02.
- Done/tests: memory success/semaphore failure, builder failure, cancelled transfer and duplicate
  notification close only still-owned FDs once; consumed descriptor numbers are immediately invalidated.

### B06 — Lease and generation manager

- Responsibility: allocation/import identity, per-frame lease and generation-safe retirement;
  excludes raw renderer callbacks and making release synonymous with GPU completion.
- Contract: `AllocationKey + FrameToken -> Lease`; `Released + ConsumerDone -> RetireRequest`.
- Owner/lifetime: shared retirement state; creator-thread device teardown waits for retained owners.
- Landing/dependencies: [Surface][surface], [entry points][entry], [Zig][zabi]; depends B02/B05.
- Done/tests: callbacks after renderer/window teardown, duplicate releases, stale slot indexes and
  resize with old leases cannot free new resources; each accepted frame has exactly one release owner.

### B07 — GL memory and semaphore importer

- Responsibility: compatible immutable memory-object storage, GL texture and semaphore imports;
  excludes GDK ownership, terminal content semantics and undocumented cross-share-group name reuse.
- Contract: `AllocationExport + ContextGeneration -> ImportInstance`; `ProducerReady -> GLWaitQueued`.
- Owner/lifetime: correct current GTK GL context; imported storage persists through all dependent uses.
- Landing/dependencies: [GTK][gtk] via [patch][patch]; depends B01/B02/B05/B06.
- Done/tests: dedicated flag set before import makes parameters immutable; exact optimal tiling/format,
  offset/size verified; context loss creates new imports, never overwrites stale-generation objects.

### B08 — GDK texture wrapper and forward readiness

- Responsibility: texture wrapper, metadata interpretation and importer-to-GDK ordering;
  excludes a claim that builder completion, snapshot creation or destruction proves last GPU use.
- Contract: `ImportInstance + FrameLease + ForwardSync -> GdkTextureLease`.
- Owner/lifetime: GTK owner wraps; GDK retains; callbacks marshal retirement to B06/B09.
- Landing/dependencies: [GTK][gtk]; depends B07 and pinned GDK contract review in B09 spike.
- Done/tests: actual cross-context sampling honors GL wait then `glFenceSync`/flush and builder
  `set_sync` only where its pinned contract is validated; wrong color/alpha/orientation rejected.

### B09 — Last-consumer completion and reverse fence broker

- Responsibility: prove final GTK/GSK sampling is done, then signal reverse synchronization;
  excludes inventing a GSK post-draw callback, using texture destruction alone or hot-path `glFinish`.
- Contract: `GdkTextureLease -> ConsumerDone(proof) | Pending | Unknown | Lost`.
- Owner/lifetime: context-correct adapter plus retained broker state; no GTK blocking waits.
- Landing/dependencies: [GTK][gtk], retirement in [Surface][surface]/[Vulkan][vk]; depends B01/B06.
- Done/tests: **early go/no-go spike**, pinned API/source evidence and delayed sampling/reuse loop;
  absent proof disables reusable opaque transport, not a callback-only or semaphore-only substitute.

### B10 — Bounded mailbox and cancellation

- Responsibility: latest-frame delivery, coalesced invalidations, generations and dropped-frame damage;
  excludes PTY queues, unbounded presentation queues and silently abandoning submitted work.
- Contract: `FrameLease -> Latest | Superseded(retire)`; `Invalidation -> CoalescedRedraw`.
- Owner/lifetime: render/GTK handoff with owned messages; retained leases outlive widget detachment.
- Landing/dependencies: [Surface][surface], [frame handoff][frame], [GTK][gtk]; B04/B06/B08/B09.
- Done/tests: three-slot saturation, stale callbacks, hidden windows and resize keep budgets bounded;
  dropped frames retire GPU obligations and request full redraw initially to preserve damage correctness.

### B11 — Route selection and honest fallback

- Responsibility: separate content backend, transport and GTK renderer selection; excludes command
  replay, automatic backend substitution against explicit policy and changing `GDK_DISABLE=vulkan`.
- Contract: `CapabilityOffer + Policy + Failure -> RouteDecision(reason)` before session presentation.
- Owner/lifetime: startup owner selects; bounded recovery changes affected route, not PTY/session state.
- Landing/dependencies: [entry points][entry], [Zig adapter][zabi], [GTK][gtk]; depends B01/B02/B10.
- Done/tests: unsupported consumers choose memory; strict Vulkan/no-fallback respected; memory and native
  Ghostty GL remain independently testable; report attempted/selected transport without restart loops.

### B12 — Accounting and measurement

- Responsibility: slot, padded allocation, host/device, FD, generation and pixel-transfer accounting;
  excludes logging terminal pixels or claiming speed from missing readbacks alone.
- Contract: `LifecycleEvent + TransferEvent -> BoundedCounters/TimingSamples`.
- Owner/lifetime: local counters on owners, bounded snapshots across threads; no hot-path global wait.
- Landing/dependencies: existing [Surface][surface]/[Vulkan][vk]/[GTK][gtk] boundaries; depends B03–B11.
- Done/tests: counters reconcile on every failure path; steady-state FD/byte plateaus, separate original
  uploads/diagnostic downloads/GPU copies, latency distributions with reproducible warm baselines.

### B13 — Conformance harness and build packaging

- Responsibility: backend-neutral state tests plus real optional hardware and GTK integration lanes;
  excludes software substitutes for capability evidence and premature extraction into a framework.
- Contract: `Scenario + CapabilityRecord -> Pass | Fail | Skip(reason) + EvidenceBundle`.
- Owner/lifetime: test owner owns fixtures/resources; build owner owns static-link and patch staging.
- Landing/dependencies: existing [tests][abi-tests], [GTK fixture][gtk-tests], [build][build],
  [handoff script][handoff], [manifest][manifest]; mock work independent, hardware acceptance B01–B12.
- Done/tests: reproducible tracked probe, fault injection, no leaks, staged patch reproducibility;
  actual presentation evidence is separate from diagnostic download and accepted executable identity.

## 4. Resource ownership and state protocol

Use `AllocationKey = (surface, slot, resize_generation)` and an `ImportKey` additionally containing
context/share-group generation. `FrameToken` adds a monotonically increasing sequence and lease ID.
These are semantic tuples, not proposed binary layouts. Allocation handles/import instances persist;
per-frame tokens and semaphore payload cycles do not grant a new allocation identity.

| Resource | Owner and transfer | Retirement condition |
|---|---|---|
| VkImage/memory/device | Rust shared state; FD export is not transfer | Uses/imports retired |
| Memory FD | Sender, then importer; GL consumes on success | Close only if still owned |
| Semaphore FD, either direction | Separate API-specific ownership ledger | Consumed or closed once |
| GL object/storage/texture | Import context/share group and generation | Dependent uses retired |
| Binary semaphore payload | One signal/wait pair per frame cycle | Both obligations resolved |
| GDK texture reference | GDK and wrapper retain lease state | Release is not GPU proof |
| Frame lease | One release owner; callback retains safe shared state | Release AND completion |
| Unknown submitted work | Quarantine owner, charged to total budget | Safe retirement/teardown |

Successful import invalidates the local FD immediately; failed import closes the still-owned FD.
A later failure deletes imported GL objects on their owner context and closes only remaining FDs.
Export allocation once per slot/context generation where supported, then reuse imports with per-frame
sync cycles. Context recreation gets a new import instance, not stale GL names or overwritten storage.
No retained callback may dereference a raw renderer pointer after teardown.

```text
FREE -> VK_RECORDING -> VK_SUBMITTED -> PRODUCER_READY -> EXPORTED
     -> GL_WAIT_QUEUED -> GDK_LEASED -> CONSUMER_RETIRING
     -> (CONSUMER_GPU_DONE AND LEASE_RELEASED) -> VK_REACQUIRED -> FREE
submitted state -- timeout/uncertainty --> QUARANTINED (never FREE by timeout)
```

Required GPU order: Vulkan writes, release external ownership/layout, producer semaphore signal;
GL wait with agreed layout; context-correct forward fence/flush and validated builder sync; actual
GTK/GSK sampling; final-consumer completion; reverse signal; Vulkan wait/acquire before overwrite.
A fence before GTK draws proves readiness, not consumer completion. Snapshot submission and texture
destroy callbacks do not by themselves prove hardware completion. B09 must identify a real supported
mechanism on pinned GTK/GSK, its threads, and what covers *all* retained sampling references.

An isolated bounded correctness test may use `glFinish` and diagnostic download; neither qualifies
the production hot path. No production `glFinish`, `vkDeviceWaitIdle` or infinite GTK wait. Initial
producer CPU waits are bounded on the render worker. AT05 must retain every submitted resource on
failed/unknown waits before reusable slots are enabled; adding external semaphores is not its fix.

## 5. Budgets, cancellation and recovery

- Allocate lazily, maximum three live slots per surface; retired generations consume slot/byte budget
  until safe. If resize cannot fit while old frames are leased, defer/coalesce rather than add slots.
- Keep 64 MiB pixel-frame validation separate from padded driver allocation sizes and binding offsets.
  Set explicit per-surface and shared-device host/device/FD/old-generation limits before enabling.
  Do not eagerly triple both images and readback buffers; allocate fallback staging only within budget.
- Unknown completion consumes a bounded quarantine budget and bounded retirement deadline. On either
  limit, stop the accelerated route and further allocations; retain its bounded unsafe-to-free state
  until safe teardown. No repeated recovery generations or unlimited retained-resource leak is allowed.
- Resize stops old presentations, not ownership. Shutdown stops submissions, detaches mailboxes/widgets,
  drains or quarantines with bounded attempts and retains device state through surviving callbacks.
  One window closing cannot free another's device. Report unresolved retirement explicitly.
- Cancellation before submission can unwind immediately. After submission, finish/retire sync and
  release obligations even if never presented; carry damage forward or request full redraw.

| Outcome | Decision and required evidence |
|---|---|
| Unsupported capability/version/old peer | Memory negotiation; no reinterpretation or GPU work |
| Malformed descriptor, invalid extent/offset | Reject before allocation, import or ownership transfer |
| Import/build failure | Per-handle unwind; retain submitted work; bounded visible fallback |
| Saturation/budget exhaustion | Coalesce/defer; fallback only if its staging also fits |
| Timeout/unknown completion | Pending/quarantine; no reuse; route shutdown at quarantine limit |
| Actual device loss | Distinct lost result; stop affected work, bounded recovery and safe teardown |
| Context loss/migration | Invalidate imports, retain old uses, new generation and capability probe |
| No qualified route under strict policy | Explicit error; no silent content-backend change |

Select startup transport separately from content backend and GTK backend. Preserve the current
`GDK_DISABLE=vulkan` baseline; GTK Vulkan and native Wayland need separate qualification. Recovery
must never replay commands, restart PTYs or rerun ARXANT turns. Label memory output as non-zero-copy.

## 6. Execution DAG and owner handoffs

```text
W0 hardware/lifecycle probe ----+--> W1 ABI proposal/agreement --> W2 ABI + mocks
W0 last-consumer feasibility ---+                              |
W0 AT05 lifetime closure --------------------------------------v
                                      W3 Rust slots -> W4 GTK adapter
                                               \_______|________/
                                                       v
                                              W5 integration/qualification
                                                       v
                                              W6 conditional carve-out
```

All task cards below are OPEN; artifacts and checks are required handoff outputs, not completed work.

- [ ] **W0-P: reproducible probe/lifecycle record — hardware owner.** Create a tracked, bounded fixture
  under the existing renderer tests after agreeing its proposed filename. Output provenance, exact
  query/import trace and FD/object cleanup ledger. Verify the supplied t420 route and partial failures;
  record unsupported lanes as skips. No production source ownership or reusable-slot claim.
- [ ] **W0-C: final-consumer feasibility — GTK investigator.** Output pinned GDK/GSK contract/source
  citations, context/thread map, forward `set_sync` validation and reverse completion prototype proof.
  Test delayed real sampling over many alternating frames, not just texture download. Explicit go/no-go:
  absent safe final-consumer proof, stop reusable-route work and retain memory/native GL selection.
- [ ] **W0-L: AT05 submitted-resource closure — Rust owner.** Own [Vulkan][vk] and affected tests;
  output failing-wait reproducer, lifetime repair and bounded retirement evidence. Distinguish timeout,
  submission error and device loss; verify no in-flight frees. Hand off before W3 touches Vulkan.
- [ ] **W1: agreement — ABI owner.** Output reviewed descriptor/ownership proposal, error taxonomy,
  semaphore cycle table, quarantine limits and C/Rust/Zig compatibility matrix. Decide extension versus
  coordinated version and approve pinned consumer mechanism. No production changes before agreement.
- [ ] **W2: contract and mocks — ABI owner.** Own C header, Rust ABI/entry points and Zig mirror plus
  ABI tests; output negotiated API and deterministic lifecycle/FD fault tests. Check old peers, sizes,
  overflow, malformed handles and duplicate/stale callbacks; mocks cannot qualify hardware ordering.
- [ ] **W3: lazy slots and producer — Rust owner.** Own Surface/Vulkan only after W0-L and W2 handoff;
  output B03/B04/B06 slot lifecycle and producer traces. Test saturation, submitted cancellation,
  old generations, no raw-pointer teardown callbacks and reverse reacquisition; reuse stays gated on W4.
- [ ] **W4: GTK import/retirement — GTK owner.** Own materialized GTK/frame adapters and, exclusively,
  maintained patch plus manifest; output B05/B07/B08/B09 integration and pinned context evidence.
  Verify successful/failed imports, owner-context deletion and last-consumer proof from W0-C in real GSK.
- [ ] **W5: bounded delivery and qualification — integration owner.** After explicit Rust/GTK release,
  own B10/B11; test owner runs B12/B13 with separate build directories. Output the evidence
  package below, recorded failures/skips and enablement recommendation limited to qualified stacks.
- [ ] **W6: conditional carve-out — API owner.** Only after W5, output narrow API freeze, second-consumer
  justification or local-module decision, packaging plan and unchanged conformance results.

Shared-checkout scheduling: claim exact existing ranges, new-file claims only for new artifacts;
release before handoff and re-read current revisions. No overlapping Surface/Vulkan edits: W0-L, W3
and W5 are serialized even where conceptual components are independent. One GTK owner serializes all
patch/manifest updates; other owners provide reviewed handoff diffs/requirements rather than edit them.
Separate fixture work may run concurrently with disjoint files; assign those filenames first. Existing
unrelated work stays intact. Every handoff includes touched ranges, contract revision, test commands,
results, remaining uncertainty and the next owner's explicit acceptance. No commits or branch changes.

## 7. Qualification and evidence package

- [ ] Mocks: all descriptor/FD/lease failure paths, semaphore cycles, mailbox drops and generation races;
  focused tests and applicable allocation/thread sanitizers, followed by broader tests/lint after code.
- [ ] Hardware: many alternating frames with asymmetric corner colors, alpha/color-space and orientation
  oracle; visible GTK window presentation distinct from download verification. Exercise glyphs/images,
  light/dark themes, multiple windows, fractional DPI/monitor moves, hidden/minimized windows and resize
  with leased old frames. Exercise delayed consumers, lost contexts, partial imports and AT05 errors.
- [ ] Lifetime ledger: per-slot allocations and padded sizes; steady-state FD counts plateau; host/device
  and old-generation peaks stay within agreed limits; shutdown/failed import close/release exactly once.
- [ ] Transfer ledger: accelerated steady-state output CPU readback/upload bytes both zero; original
  glyph/image uploads and diagnostic downloads separate; GPU copies measured/reported, not concealed.
- [ ] Performance: repeated warm identical workloads against memory transport and native Ghostty GL;
  p50/p95/p99/max input-to-present, queue age and frame latency, allocations/frame, sample count and
  measurement method. Pin dimensions, font, scale, theme, compositor, driver and GTK renderer.
- [ ] Evidence archive: source/patch revisions, device/context UUIDs, capability queries, selected route,
  lifecycle traces, presentation captures, counter/timing results and failure/skip matrix. Store as
  reviewable artifacts without terminal-content dumps. Downloads alone cannot prove presentation.
- [ ] Qualification decision: t420-only success is not portability. DMA-BUF, other GPUs/drivers, GTK
  Vulkan and native Wayland remain explicitly unqualified until independently exercised. Accepted
  `arxant-terminal` identity/cutover remains a separate gate; this plan needs no driver modifications.

## 8. Carve-out only after integration qualification

Freeze the narrow API and ownership semantics first. If a second real consumer warrants it, move only
validated generic descriptors/validation, ownership and synchronization policy, and backend-neutral
conformance machinery into a minimal bridge library. Keep Vulkan allocation/submission and GL/GTK
adapters behind clean boundaries; keep renderer compositing and Ghostty parser/font/Kitty semantics out.
Use the existing static-link build. No new IPC, daemon, plugin system or dependencies without a concrete
need. Without another consumer, retain local modules and deliver separation plus tests, not a framework.
Canonical API documentation stays with the contract/header; do not copy public C layouts into this plan.

Extraction DoD: unchanged ABI negotiation and state tests, adapter integration matrix still passing,
no new lifetime owners, no added transfers, build provenance preserved and measured regressions resolved.
Driver changes are a last contingency outside this plan, not a prerequisite or authorized next task.

## 9. Verification entry points and migration note

For eventual code tasks, existing entry points below run from repository root with prerequisites
prepared. They are not executed for this documentation-only change; use separate build directories.

```sh
BUILD_DIR=build-terminal-interop sh scripts/build_terminal.sh prepare
BUILD_DIR=build-terminal-interop sh scripts/build_terminal.sh build
cargo test --offline --manifest-path desktop/renderer/Cargo.toml \
  --target-dir build-terminal-interop-tests
BUILD_DIR=build-terminal-interop-handoff sh scripts/test_terminal_handoff.sh
make tests
make lint
```

The [build script][build] deliberately exits nonzero after a Ghostty-only build: accepted ARXANT
identity and GTK handoff remain unverified. Preserve/report that gate, never bypass it or call it a
release pass. The [existing handoff][handoff] requires a real X11 `DISPLAY` and currently tests the
memory route; it does not already implement the proposed opaque hardware suite. Missing cached
prerequisites are blockers, not permission to install or change defaults. Documentation checks cover
relative links/heading anchors, explicit untracked-file whitespace, and target `git diff --check`.
No ABI or storage migration occurs in this document; future coordinated rebuild follows [§5.4.6][s6].

### 9.1 Phase 1 (AT-02) B09–B13 test coverage added

The following coverage is now implemented in the [C ABI test][cabi-test], the
[GTK handoff fixture][gtk-tests], the [Zig mirror][zabi], and the [handoff script][handoff].
It exercises the ABI and handoff machinery without implementing the proposed bridge. Checks listed
below are the exact commands the author ran on this checkout; anything not listed was not run.

- `desktop/renderer/arxant_renderer.zig`: added a `TransportSelection` enum (`dmabuf`,
  `opaque_fd_gl`, `memory`) with `toPolicy(strict)` plus a `zig test` case asserting the
  `preferred_transport` and strict-fallback mapping for each transport.
- `desktop/renderer/tests/test_c_abi.c`: added assertions for `AtRoutePolicy` validation of
  `AT_TRANSPORT_DMABUF` / `AT_TRANSPORT_OPAQUE_FD_GL` / `AT_TRANSPORT_MEMORY` plus out-of-range
  transport and strict-fallback rejection; `AtOpaqueFdGlDesc`
  `consumer_sync_kind`/`consumer_sync_fd` invariants (NONE forbids a live FD, semaphore/sync-file
  kinds require a valid FD, unknown kinds rejected); and `AtExportedFrame` DMA-BUF vs memory
  field invariants (memory: host pixels, no planes, zero fourcc/modifier; DMA-BUF: no host
  pixels, 1..4 planes, non-zero fourcc) via a synthetic descriptor plus the live polled memory
  frame.
- `desktop/renderer/tests/gtk_x11_handoff.c`: added (a) a non-window `run_non_gl_scenarios()`
  covering absent-GL-extension memory fallback, a conditional DMA-BUF skip logged cleanly when
  `VK_EXT_external_memory_dma_buf` is absent, > 3 rapid-submit mailbox coalescing with
  `allocated_slots <= AT_DEFAULT_MAX_BUFFER_POOL`, a 80x64 -> 119x73 resize generation handoff that
  rejects a stale `at_frame_notify_consumer_done` with `AT_INVALID_ARGUMENT` while the new
  generation renders, and two independent `at_surface` instances in one renderer; and (b) an
  opaque-FD multi-frame W0-C path that records per-slot visits to assert slot reuse across >= 4
  consecutive imports, imports/signals `desc.consumer_sync_fd` via `glImportSemaphoreFdEXT` +
  `glSignalSemaphoreEXT` when `consumer_sync_fd >= 0`, and asserts `open_fds == 0` plus zero
  quarantined slots after the final texture is released.
- `scripts/test_terminal_handoff.sh`: now honours `CARGO_TARGET_DIR` (falling back to
  `$BUILD_DIR/cargo`) for Cargo build isolation.

Checks personally run (results recorded against the static library built before the concurrent
renderer-source edits began):

```sh
cargo build --offline --manifest-path desktop/renderer/Cargo.toml --target-dir /tmp/at02-t3-target
cc -std=c11 -Wall -Wextra -Werror -I desktop/renderer/include desktop/renderer/tests/test_c_abi.c \
  /tmp/at02-t3-target/debug/libarxant_renderer.a -lpthread -ldl -lm -o /tmp/test_c_abi
/tmp/test_c_abi            # ALL C ABI TESTS PASSED! (13 steps)
clang-format -i desktop/renderer/tests/test_c_abi.c desktop/renderer/tests/gtk_x11_handoff.c
DISPLAY=:0 /tmp/gtk_x11_handoff   # GTK handoff passed; W0-C opaque=4, open_fds==0, no quarantine
shellcheck scripts/test_terminal_handoff.sh   # clean
```

`zig test` was not run: no Zig toolchain is installed in this checkout. A full
`scripts/test_terminal_handoff.sh` re-run was blocked at its `cargo build` step by concurrent,
in-progress renderer-source edits from another worker (missing `new_for_renderer` arguments), not by
these test additions; the handoff fixture itself was compiled and run directly and passed.

[s1]: ARXANT_TERMINAL_LINUX_SPEC.md#541-opaque-fd-gl-transport-decision-and-evidence-boundary
[s2]: ARXANT_TERMINAL_LINUX_SPEC.md#542-capability-negotiation-and-abi-evolution
[s3]: ARXANT_TERMINAL_LINUX_SPEC.md#543-bounded-slots-bidirectional-synchronization-and-teardown
[s4]: ARXANT_TERMINAL_LINUX_SPEC.md#544-failure-policy-and-exact-transport-diagnostics
[s5]: ARXANT_TERMINAL_LINUX_SPEC.md#545-staged-deliverables-and-acceptance-checklist
[s6]: ARXANT_TERMINAL_LINUX_SPEC.md#546-compatibility-migration-and-driver-contingency
[cabi]: ../../desktop/renderer/include/arxant_renderer.h
[rabi]: ../../desktop/renderer/src/abi.rs
[zabi]: ../../desktop/renderer/arxant_renderer.zig
[entry]: ../../desktop/renderer/src/lib.rs
[surface]: ../../desktop/renderer/src/surface.rs
[vk]: ../../desktop/renderer/src/vulkan.rs
[gtk]: ../../desktop/vendor/ghostty/src/apprt/gtk/class/render_surface.zig
[frame]: ../../desktop/vendor/ghostty/src/renderer/arxant/Frame.zig
[patch]: ../../desktop/patches/ghostty/0001-arxant-renderer.patch
[manifest]: ../../desktop/patches/ghostty/PATCHSET.json
[abi-tests]: ../../desktop/renderer/tests/abi_tests.rs
[cabi-test]: ../../desktop/renderer/tests/test_c_abi.c
[thread-tests]: ../../desktop/renderer/tests/thread_tests.rs
[vk-tests]: ../../desktop/renderer/tests/vulkan_tests.rs
[gtk-tests]: ../../desktop/renderer/tests/gtk_x11_handoff.c
[build]: ../../scripts/build_terminal.sh
[handoff]: ../../scripts/test_terminal_handoff.sh
