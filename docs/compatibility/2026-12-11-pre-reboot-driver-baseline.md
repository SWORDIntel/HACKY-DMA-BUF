# Pre-reboot driver baseline — 2026-12-11

Captured at **15:46 UTC on `7.0.14-30-pve`**. The operator plans to reboot shortly into a newer kernel. `7.0.14-33-pve` is present on disk with an initramfs and NVIDIA DKMS files; the selected boot entry and the kernel that actually starts have not been verified. No reboot, module load or system configuration change was performed for this record.

## Confirmed findings

| Area | Observed before reboot | Interpretation |
| --- | --- | --- |
| NVIDIA compute | GeForce GTX 750 (`sm_50`), loaded NVIDIA driver `550.163.01`. `nvidia-smi` enumerated the card. Both `cuInit(0)` and `cudaGetDeviceCount` returned `999` (`CUDA_ERROR_UNKNOWN`). CUDA 12.4 was present. | NVML enumeration is not evidence that CUDA initialization or a kernel launch works. The rebuilt KEYSTONE library contains `sm_50` device code, but `make check` verified CPU fallback only. |
| UVM availability | `nvidia`, `nvidia_modeset` and `nvidia_drm` were loaded. Neither `/sys/module/nvidia_uvm` nor `/dev/nvidia-uvm` was present. `modprobe --show-depends nvidia-uvm` could not resolve that name; `nvidia-current-uvm` resolved to installed DKMS files. | A concrete loaded-state/name-resolution gap, **not a missing DKMS build**. `nvidia-current`, `nvidia-current-uvm` and `nvidia-current-drm` had matching `vermagic` on both releases. The dry run does not prove loading would succeed. |
| Driver package versions | NVIDIA driver, `libcuda1` and DKMS `550.163.01-2`; `nvidia-modprobe` `570.133.07-1`. | Helper/version skew and alias resolution are investigation leads, not a confirmed cause of error 999. |
| Module verification | The kernel reported `nvidia: module verification failed: signature and/or required key missing - tainting kernel`, then initialized NVIDIA DRM. | Signature warning, not an observed load rejection of the main NVIDIA driver. No NVIDIA Xid, API mismatch, unresolved symbol or kernel oops was found in the captured ring; absence from that capture is not proof none occurred. |
| USB Wi-Fi | `rtw88_8821au`, firmware `42.4.0`: 76 `firmware failed to leave lps state` and 22 `failed to get tx report from firmware` messages in the captured ring. | Separate firmware/power-save and TX reporting problems; no demonstrated relation to NVIDIA or DMA-BUF. Compare rates over similar observation windows. |
| USB host/controller | `xhci-pci-renesas` could not load `renesas_usb_fw.mem` and reported fallback to ROM. Four USB address attempts separately reported protocol error `-71`. | Keep the firmware fallback and USB enumeration errors separate; no causal link established. |

The ordinary user could not read `dmesg` and its journal view covered only the later part of this boot. A noninteractive privileged **read** captured the kernel ring including early driver initialization. The table describes that bounded capture, not every driver on the machine.

## Graphics scope is separate

The [November GTX 750 record](gtx750-gtk-x11-20261117.json) covers Vulkan `OPAQUE_FD` → OpenGL → GTK/X11 handoff; that is **not DMA-BUF**. The historical driver snapshot did not advertise `VK_EXT_external_memory_dma_buf`.

On the same kernel after applying the [ARXANT interop updates](../../renderer/README.md#arxant-interop-updates), the standalone GTK 4.18.6/X11 harness [passed again](gtx750-gtk-x11-20261211.json): four opaque-FD GL frames, memory fallback scenarios, resize/pixel checks and one release per lease. It **skipped** the native DMA-BUF case because the selected Vulkan device exposed no exportable modifier. The renderer's existing NVIDIA safeguard demoted memory transport to host composition to avoid a known GL/Vulkan fence-teardown hazard; the run did not reproduce a driver crash. Wayland, the full terminal application, and CUDA kernel execution were not verified. A new kernel is not evidence that the Vulkan extension or working import is now available.

The same harness with only the Lavapipe Vulkan ICD selected [passed a separate DMA-BUF import check](lavapipe-gtk-x11-20261211.json). The producer was llvmpipe (Mesa 25.0.7, CPU Vulkan). GTK imported one 64×64 `AB24` buffer with linear modifier `0`; all 4,096 downloaded pixels matched. This does not qualify native NVIDIA DMA-BUF or direct scanout.

## First checks after reboot

1. Record `uname -r`, the new boot ID privately, GPU/driver versions, loaded modules, device nodes, DKMS `vermagic` for the **running** release, and matching kernel-ring warnings. Compare the two UVM names with `modprobe --show-depends` before considering any driver changes.
2. Before changing module or package configuration, rerun the same CUDA init and enumeration probes. If both pass, require an actual small GPU kernel with checked results to mark compute recovered. If they fail, preserve the exact result and continue with CPU fallback; do not treat `nvidia-smi` or an installed DKMS build as success.
3. In the intended display session, record the actual Vulkan device, GL device UUID, external-memory/DRM-modifier capabilities and GTK consumer formats. Test pixel contents, resize and lease release on the negotiated route. Record OPAQUE_FD and native DMA-BUF independently; keep unsupported routes marked unsupported.
4. Append a new dated record rather than rewriting this baseline. Until the new boot is measured, leave its CUDA and graphics status **unknown**.

## Evidence receipt

The private capture is under the HAX state artifact directory, entry `hacky-dma-buf-pre-reboot-20261211T154629Z-K73pC9`. Raw logs include machine identifiers and are intentionally not stored in the repository. `SHA256SUMS` covers the capture.

- `driver-baseline.log`: `f9924f9840d46249794f27d12126db93488c466ae1808a2cbbcda50e57a5842f`
- `kernel-relevant.log`: `ced3507cfad0cb751a262ba739d7696ab816021b5ca49c237e30d1095516a31b`
- `kernel-ring.log`: `6e6777caf594dc9930b2cac925d5fdf4386b7feabe505d4e8cf051c7a0a3ed5b` (complete ring available at capture time).
- `interop-validation/gtk-x11-final.log`: `c8b32d75e952af8d163539b613f182beebbf9258f7a062c12f6f6c6892c937e8` (default GTX 750 producer).
- `interop-validation/gtk-x11-lavapipe.log`: `32db47c8ca216a47547110d65fd85ecbd285833461889bf10f67518c2fa6ba9f` (CPU Vulkan comparison).
- `interop-validation/vulkan-lavapipe-summary.log`: `1107951a9d5f32a7d52810cc7fd2df78c2fbf06d3a334f8621008c418343e437` (reports `PHYSICAL_DEVICE_TYPE_CPU`).
- HAX diagnostic baseline: `ds-4fae5769-e5d1-411d-ad68-0ff00002ea9e`.
