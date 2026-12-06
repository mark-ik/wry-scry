# Frame transfer policy plan

**Status (2026-12-05): in progress.**

**Release note (2026-12-06):** 0.7.3 was published with this API, which broke
semver (a new `WebSurfaceError` variant and five new fields on
`WebSurfaceFeatureCapabilities`). Ruling: 0.7.4 from `release/0.7.x` restores
0.7.2's public types, and `main` ships this API as 0.8.0 with the growing types
marked `#[non_exhaustive]`. Neither is published yet.

## Goal

Give every Scry web-surface producer and wgpu texture import path an explicit
`FrameTransfer::{PreferGpu, GpuOnly, CpuOnly}` choice. Preserve existing method
signatures and existing mode defaults, including the macOS native-overlay
startup behavior. A strict request must either be honored or return a typed
unsupported-transfer error. The producer-plus-import front door owns the
PreferGpu fallback so callers do not have to orchestrate retries.

## Phases and done-conditions

### Public contract and compatibility

- Export the `FrameTransfer` name and three requested variants, with default
  behavior matching today's preference without changing existing
  `acquire_frame` or `TextureImporter::import_frame` call shapes.
- Expose `TransferPath::{Gpu,Cpu}` from the producer/import convenience call so
  hosts can report the completed route; preserve the old return shape by
  delegating and discarding the tag.
- Keep `ImportOptions` struct-literal callers source-compatible; add transfer
  selection through a separate options/builder surface.
- Provide a checked API accepting any `WebSurfaceFrame`; CPU RGBA/decoded PNG
  frames upload into the supplied wgpu host device. Native frames import only
  under policies that permit GPU transfer.
- The producer-plus-import API tries GPU first for PreferGpu, then requests a
  CPU frame and host upload when GPU acquisition/import is unavailable. GpuOnly
  never takes that fallback; CpuOnly never attempts native GPU import.
- The tagged importer API returns `NotReady` for a still-active pending GPU
  stream. Its new nonblocking counterpart returns `None` while pending. A CPU
  fallback tag is returned only after CPU capture and host upload both succeed.

### Producer modes

- Implement `acquire_frame_with_transfer` on all Scry producer backends and the
  overlay-only producer; old `acquire_frame` remains unchanged.
- Windows CPU-only uses a decoded WebView2 PNG snapshot; GPU-only uses the
  native WGC frame path.
- macOS CPU-only uses `takeSnapshot:`. GPU-only requires an explicitly started
  ScreenCaptureKit session; default construction remains overlay-only.
- GTK 4.1 and GTK 6 CPU-only use a one-at-a-time asynchronous RGBA snapshot
  request/poll path; resize-stale completions are discarded. GPU-only is typed
  unsupported while no native GPU frame is available.
- WPE CPU-only copies the retained current WPE buffer before requesting another
  capture; if none is retained, it arms the CPU callback before one bounded
  GLib MainContext iteration. GPU-only pumps once with CPU capture disabled.
  PreferGpu polls native DMABUF first, then returns CPU pixels only for an
  unseen SHM/no-native publication or after the importer explicitly requests
  CpuOnly fallback. It returns None for an unchanged native publication whose
  DMABUF was already consumed.

### Verification

- Test both directions: CPU frames are accepted and host-uploaded in CpuOnly;
  native frames are imported in GpuOnly; each strict opposite path returns the
  typed unsupported result rather than silently switching transfer modes.
- Test PreferGpu with native success, CPU-only backend fallback, and a GPU
  import rejection followed by CPU acquisition/upload where that backend can
  provide a CPU frame.
- Exercise producer modes on Windows, macOS, GTK 4.1, GTK 6, and WPE; retain
  the existing wgpu 28/29/30 rows and crates.io-only dependency resolution.

## Findings (2026-12-05)

- `WebSurfaceProducer::acquire_frame()` is the producer boundary and currently
  has no transfer policy. `TextureImporter::import_frame` accepts only
  `NativeFrame`; `ImportOptions.allow_copy_fallback` is currently ignored.
- Current CPU frame sources are GTK 4.1 and GTK 6 RGBA capture; WKWebView has a
  CPU snapshot method; WebView2 has PNG snapshot capture. WPE currently exports
  DMABUF frames only in Scry.
- T-PC Fedora 44 installs WPEWebKit 2.54.3 and exports
  `wpe_buffer_import_to_pixels(WPEBuffer*, GError**)`; WPE's
  `buffer-rendered` callback copies DMABUF descriptors and releases the
  `WPEBuffer` immediately. The returned `GBytes` storage is owned by the
  WPEBuffer and copied before release; the installed C example does not unref
  that borrowed result. An earlier repeated-capture run with an unref crashed
  in allocator metadata; the corrected ownership completed a 600-second WPE
  CPU/preferred-fallback soak.
- Native T-PC gates now pass WPE GPU-only Vulkan import (2-plane AMD DCC
  DMABUF, 4096 sampled pixels within ±8), WPE CPU-only host upload, strict
  opposite-path refusal, and forced PreferGpu fallback after a GL/Vulkan
  backend mismatch. The WPE native input gate now also observes its registered
  `wpe://hello` page and a trusted page-side keydown; the key currently arrives
  as `Unidentified`, so character metadata is not qualified. GTK 4.1 and GTK 6
  both pass CPU-only transfer and typed
  GpuOnly refusal. GTK 4.1 native input, cookies, schemes, popup request,
  profile isolation, cursor, IME-focus observability, DOM drop, and download
  runtime modes pass. GTK 6 input reaches DOM only through untrusted JS
  synthesis; its cookie, scheme, profile-isolation, download, and CPU transfer
  modes pass.
- GTK 4.1's `--popup-test` demonstrated `NewWindowRequested` while its public
  capability response said `popups: Unsupported`; that response has been
  corrected to Supported and is covered by the GTK capability unit assertion.
- Windows transfer verification now uses the renderer's nonblocking
  `try_acquire_frame` loop. WebView2 PNG capture is requested and polled across
  redraws, rather than waiting synchronously in `ApplicationHandler::resumed`.
- Mark directed that Graft's eventual shared policy type should be re-exported
  by Scry only after the matching crates.io release is available. Scry must not
  widen the released Graft requirement before then.

## Progress

- 2026-12-05: Baseline Scry backend-parity and stability work landed at
  `22e022a`; this is a follow-on objective. Graft's shared policy type remains
  unreleased, so Scry implements the compatible three-choice API locally.
- 2026-12-05: WPE CPU pixel import/fallback lifetime and 600-second soak,
  GTK 4.1/6 transfer modes, and GTK 4.1/6 browser runtime modes passed on the
  T-PC native display.
- 2026-12-05: Extended the native WPE input gate with page-observed keydown and
  custom-scheme receipts; both passed on T-PC. Updated active browser and
  platform-ceiling tables with these results and the WebKitGTK 6 untrusted
  mouse/key/wheel behavior. Unexercised rows stay open.
- 2026-12-05: The Windows transfer candidate built and passed headed on
  WebView2/WGC + RTX 4060/DX12. The test observed a native frame, asynchronously
  captured a real 450x600 WebView2 PNG, checked the known center pixel, rejected
  it under `GpuOnly`, and uploaded it under `CpuOnly` and `PreferGpu`.
- 2026-12-05: The M4 candidate built and its signed
  `org.merely.scry.hardware-demo` app saved a real 2048x1536 WKWebView
  `takeSnapshot` while the console session was reported locked. This qualifies
  the CPU snapshot route only. The earlier ScreenCaptureKit soak is separate
  evidence; lock/occlusion prevented claiming a new compositor presentation.
  Intel Mac remains pending a graphical login.
- 2026-12-05: Current-source GTK 4.1/GTK6 transfer gates passed on T-PC using
  the new nonblocking API: the real 800x600 CpuRgba frame arrived after 5 / 4
  idle polls respectively; both immediately refused GpuOnly. Both demo checks
  and a combined `cargo check -p demo-linux -p demo-linux6` passed.
- 2026-12-05: Current-source WPE static-page Vulkan-to-GL PreferGpu fallback
  passed without animation. A separate 600-second tagged CPU-fallback soak
  consumed 1,201 frames in 600,027 ms, with no denied samples and stable 135
  descendant FDs; tree RSS dropped by 335,888,384 bytes from after warm-up to
  the final minute as startup workers exited.
- 2026-12-05: Windows transfer candidate built and passed headed on
  WebView2/WGC + RTX 4060/DX12. Windows 600-second stress completed 3,272
  frames in 600,017 ms; minute-two to final-minute private bytes rose about
  3.06 MiB and RSS about 8.61 MiB, with handles decreasing by 60.
- 2026-12-05: Final-source WPE `try_import_from_producer_with_path` gates passed
  directly on T-PC: CpuOnly polling/host upload, GpuOnly→Gpu on Vulkan,
  same-static-page PreferGpu→None after consuming its native publication,
  changed-page PreferGpu→Gpu on Vulkan, and forced GL import mismatch
  PreferGpu→Cpu from the retained WPE buffer. Default Linux library tests
  passed 18/18; WPE-feature tests passed 58 with one ignored runtime smoke.
- 2026-12-05: Cue's WPE nonblocking CPU-only consumer probe reported 51 fresh
  frames with 50 gradient/marker checks. The receipt used an earlier WPE source
  revision; a rerun against the exact final producer hash is pending.
- 2026-12-05: The native WPE multi-instance probe navigated two producers to
  distinct pages, observed separate navigation events, and received a DMABUF
  from each. It did not compare pixels; repeated construct/drop and counts
  above two remain unverified. Current parity docs no longer claim a singleton
  restriction.
