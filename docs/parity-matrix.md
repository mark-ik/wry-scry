# Capability parity matrix

Cross-backend capability comparison for `scrying`'s `WebSurfaceProducer`
impls. Each column is a backend; each row is a capability the producer
trait (or producer-inherent API) can surface to the host.

Legend:

- ✔ — producer exposes the operation and reports it supported; runtime
  exercise is noted separately where a headed/platform gate exists.
- ⚠ — implemented but with a documented caveat (see footnotes).
- ✘ — not implemented / structurally unavailable on this backend.
- `✘` — no supported host-facing operation; the producer reports it
  unsupported through `WebSurfaceFeatureCapabilities`.

Authoritative sources for this matrix:
[`scrying/src/webview2_composition_producer.rs`](../scrying/src/webview2_composition_producer.rs),
[`scrying/src/wkwebview_producer/mod.rs`](../scrying/src/wkwebview_producer/mod.rs),
[`scrying/src/webkitgtk_producer/mod.rs`](../scrying/src/webkitgtk_producer/mod.rs),
[`scrying/src/webkit6_producer/mod.rs`](../scrying/src/webkit6_producer/mod.rs),
[`scrying/src/wpe_producer/mod.rs`](../scrying/src/wpe_producer/mod.rs),
[`docs/wpe-deployment.md`](wpe-deployment.md), and the
[Phase 4 strategy doc](../design_docs/2026-05-15_phase4_strategy.md).
`WebSurfaceFeatureCapabilities` is the producer's host-facing support answer
for touch, IME, find, PDF, profile isolation, and process recovery. Backend
unit tests assert these answers; they do not claim an end-to-end runtime test
of every operation. The demo suites cover the individual runtime operations
listed in their mode descriptions.

| Capability | WebView2 (Windows) | WKWebView (macOS) | WebKitGTK 4.1 (`webkitgtk-fallback`) | WebKitGTK 6.0 (`webkit6`) | WPE (`wpe`) |
| --- | --- | --- | --- | --- | --- |
| Frame transport | Shared D3D11 texture via WGC (`ImportedTexture`) [^win-frame] | CPU snapshot + ScreenCaptureKit → `IOSurface`/`MTLTexture` (`ImportedTexture`) [^mac-frame] | CPU snapshot (`CpuRgba`) via `webkit_web_view_get_snapshot` | CPU snapshot (`CpuRgba`) via `GtkWidgetPaintable` → `GskRenderer::render_texture` → `GdkTextureDownloader`, with legacy `webkit_web_view_get_snapshot` fallback; GPU import ⚠ [^wk6-dmabuf] | DMABUF fds + optional `VkSemaphore` opaque fd (`DmaBufImage`) [^wpe-dcc] |
| Navigation (load HTML, load URL, wait_for_load) | ✔ | ✔ | ✔ | ✔ | ✔ |
| Resize at runtime | ✔ | ✔ | ✔ | ✔ | ⚠ [^wpe-resize] |
| Keyboard input dispatch | ✔ [^win-native-input] | ✔ | ✔ [^gtk-input] | ⚠ [^wk6-input-js-only] | ⚠ [^wpe-key-input] |
| Mouse input dispatch | ✔ [^win-native-input] | ✔ | ✔ [^gtk-input] | ⚠ [^wk6-input-js-only] | ✔ |
| Pointer input dispatch (pen/stylus) | ✔ | ✔ | ✔ | ⚠ [^wk6-input-js-only] | ✔ |
| Touch input dispatch | ✘ [^win-touch] | ⚠ [^mac-touch] | ⚠ [^gtk-touch] | ⚠ [^wk6-touch] | ✘ [^wpe-touch] |
| Scroll input dispatch | ✔ | ✔ | ✔ | ⚠ [^wk6-input-js-only] | ✔ |
| Cookie get/set/delete | ✔ | ✔ | ✔ | ✔ | ✔ |
| Custom URL scheme handlers | ✔ | ✔ | ✔ | ✔ | ✔ [^wpe-scheme-coverage] |
| Cursor-shape reporting | ✔ | ✔ | ✔ | ✔ [^wk6-cursor-coverage] | ✔ [^wpe-cursor-coverage] |
| IME observability (focus/change/blur) | ⚠ [^win-ime] | ✔ | ⚠ | ⚠ [^wk6-ime-coverage] | ✔ |
| Script-message bridge (host ↔ page postMessage) | ✔ | ✔ | ✔ | ✔ | ✔ |
| Download lifecycle observability | ✔ | ✔ | ✔ | ✔ | ✔ |
| Drag/drop | ✔ [^win-drag] | ✘ [^mac-drag] | ✔ [^gtk-drag] | ⚠ [^wk6-drag] | ✘ [^wpe-drag] |
| Find-in-page | ✔ | ✔ | ✘ [^gtk-find-pdf] | ✘ [^wk6-find] | ✘ |
| PDF rendering | ✔ | ✔ | ✘ [^gtk-find-pdf] | ✘ [^wk6-pdf] | ✘ |
| Persistent profile isolation | ✔ | ✔ | ✔ [^gtk-profile] | ✔ [^wk6-profile] | ✘ [^wpe-profile] |
| Process-isolation/recovery | ✔ | ✔ | ✔ | ✘ [^wk6-process] | ✘ [^wpe-process] |

[^win-frame]: WebView2 composition-controller → WinComp visual →
`Windows.Graphics.Capture::CreateFromVisual` → `Bgra8Unorm` D3D11
texture, bridged into the host as a shared NT handle for Graft import.

[^mac-frame]: WKWebView ships *two* frame transports: a CPU
`takeSnapshot:` path (one-shot, >50ms latency, `CpuSnapshot` tier) and
a ScreenCaptureKit → `IOSurfaceRef` → `MTLTexture` path for live
composited frames (`ImportedTexture` tier). The SCK path needs the
Screen Recording privacy permission. Headed hardware runs wrap the demo in
the stable `org.merely.scry.hardware-demo` app bundle and require a persistent
designated requirement so that permission survives rebuilds. The hardware
script uses a runner-safe ad-hoc signature by default; a provisioned Developer
ID/Apple Development identity can be selected with
`SCRY_MAC_CODESIGN_IDENTITY`. See
[`wkwebview_producer/mod.rs`](../scrying/src/wkwebview_producer/mod.rs).

[^wpe-dcc]: The wgpu 30 path is pixel-verified on AMD Renoir/RADV with
WPEWebKit 2.52.5 and an explicit DCC modifier. The hard integration test
sampled 4,096 center pixels through a host-owned render target; every pixel
was within ±8 of BGRA `[255, 144, 30, 255]`. Graft owns the foreign-queue
acquire and registers the established `RESOURCE` state at the wgpu HAL
boundary. See the full command and receipt in
[`docs/wpe-deployment.md#wgpu-vulkan-pixel-correctness-receipt`](wpe-deployment.md#wgpu-vulkan-pixel-correctness-receipt).

[^wpe-resize]: Upstream WPEWebKit 2.52.5 and 2.54.0 implement the headless
`WPEToplevelHeadless::resize` vfunc. This lane previously observed dimensions
remaining at the construction-time 1024×768 size, but that observation does
not establish that the vfunc is absent or that every requested extent is
ignored. A native returned-extents check is pending; until it lands, select the
intended initial size in `WpeProducer::new`.

[^wpe-touch]: Touch dispatch through `wpe_view_event` blocks indefinitely on
headless WPE because its gesture-controller/screen state is absent. The
producer's tested capability response reports touch unsupported, allowing a
host to avoid entering the blocking path. Mouse and pen are unaffected. See
[`docs/wpe-deployment.md#touch-input-hangs`](wpe-deployment.md#touch-input-hangs).

[^wpe-key-input]: The native T-PC `wpe_input` gate now observes a page-side
`keydown` with `isTrusted=true`; the current zero-keyval mapping arrives as
`event.key === "Unidentified"`, so this verifies native event delivery but
not useful character/key metadata.

[^wpe-scheme-coverage]: The native T-PC `wpe_input` gate now constructs WPE
with a registered `wpe` scheme, navigates to `wpe://hello`, and observes the
handler-served page's `chrome.webview.postMessage` receipt. The complete gate
also passes native input, script-message, cookie, and frame-liveness checks.
See [4c.5.c in the Phase 4 strategy doc](../design_docs/2026-05-15_phase4_strategy.md#L494-L517).

[^wpe-cursor-coverage]: `mouse-target-changed` → `CursorShape`
translation ships and is unit-tested; end-to-end runtime coverage
requires a real DOM hover, deferred until a non-headless WPE producer
exists.

[^wpe-drag]: Marked structurally unsupported in the producer, matching
the macOS WKWebView precedent. The producer trait keeps
`send_drag_input` available for a future host that injects HTML5
drag/drop DOM events through the JS message bridge. See the producer
guardrail comment in
[`scrying/src/wpe_producer/producer.rs`](../scrying/src/wpe_producer/producer.rs)
and [4c.4.2 in the strategy doc](../design_docs/2026-05-15_phase4_strategy.md).

[^wpe-process]: WPE's process model couples one `WebKitWebView` to one
process-global headless `WPEDisplay`; constructing a second producer in one
process has been observed to abort or hang in teardown. There is no
`web-process-terminated` recovery handler; the capability response reports
recovery unsupported. See
[`docs/wpe-deployment.md#one-wpe-display-per-process`](wpe-deployment.md#one-wpe-display-per-process).

[^wpe-profile]: WPE constructs an ephemeral `WebKitNetworkSession` and does
not configure cookie persistence. `WpeProducerConfig::data_dir` currently
scopes downloads, not browser profile storage; its capability response marks
persistent profile isolation unsupported.

[^wk6-dmabuf]: Phase A.8 wired the paintable-render capture path
(`GtkWidgetPaintable` → `GskRenderer::render_texture` → `GdkTexture`)
and probes the resulting texture against `gdk4::DmabufTexture`.
Detection works (`GDK_IS_DMABUF_TEXTURE`-equivalent type probe), but
extraction is blocked by an upstream GTK 4 API gap: through current
stable GTK 4.22, there is no public C accessor for
`GdkDmabufTexture`'s plane fds / fourcc / modifier / offset / stride
(the inverse accessors live exclusively on `GdkDmabufTextureBuilder`,
which is the *producer* side). `libgtk-4.so`'s symbol table on Fedora
44 confirms this — only `gdk_dmabuf_texture_get_type` is exported.
The producer therefore downloads pixels via `GdkTextureDownloader`
into the `CpuRgba` tier; a future `WebSurfaceFrame::Native(...)` arm
needs either a GTK upstream PR adding accessors, or a private
`GstWebKit` / web-process tap before GTK wraps the buffer. See
[`scrying/src/webkit6_producer/capture.rs`](../scrying/src/webkit6_producer/capture.rs)
module doc and the [Phase A.8 strategy
row](../design_docs/2026-05-15_phase4_strategy.md).

[^wk6-input-js-only]: WebKitGTK 6.0 ships JS-event-synthesis input
forwarding only — the GTK 3 producer's native `GdkEvent`-dispatch
primary (which closes the `isTrusted` gap via `gtk_main_do_event`) has
no analog because GTK 4 removed `gtk_main_do_event` (and
`gdk_event_new` / `gdk_event_put` with it). Synthesized DOM events
arrive with `event.isTrusted === false`; page code that
discriminates on `isTrusted` (some click-fraud defences,
`requestFullscreen()`, autoplay-gating user gestures) will reject
these events. Same caveat the macOS WKWebView producer documents. A
future native upgrade would route through `gtk4::GestureClick`
controller synthesis or direct `GdkSurface` event-queue manipulation,
both materially harder than the GTK 3 `gtk_main_do_event` call. See
[`scrying/src/webkit6_producer/input.rs`](../scrying/src/webkit6_producer/input.rs)
module doc. Fedora 44's `demo-linux6 --input-test` passed the DOM-effect probe:
mousedown, mouseup, and keydown arrive with `isTrusted === false` as stated.

Touch, find/PDF, profile, and process rows are driven by the corresponding
`WebSurfaceFeatureCapabilities` fields. The native feature-probe unit tests
assert the reported result for each backend: `unknown_host_on_windows_does_not_promise_imported_texture`,
`wkwebview_matrix_reports_async_script_and_remaining_limits`,
`capability_matrix_names_gtk_degradations`,
`capability_matrix_names_gtk6_degradations`, and `live_wpe_claims_dmabuf_import`.
These tests establish producer support status, not end-to-end browser behavior.

[^wk6-touch]: WebKitGTK 6.0 reports touch as partial because its input path
creates untrusted JavaScript PointerEvents rather than native touch events.
This is distinct from mouse/pen support and is covered by the capability probe.

[^wk6-cursor-coverage]: `mouse-target-changed` → `CursorShape`
translation ships and is unit-tested in `webkit6_producer/cursor.rs`;
end-to-end runtime coverage requires a real DOM hover and a non-headless
WebKit6 host.

[^wk6-ime-coverage]: `scryIme` UCM handler + DOM
focusin/focusout/input/selectionchange observer ships and is
unit-tested in `webkit6_producer/ime.rs` (5 `parse_event` tests
verbatim from the GTK 3 / WPE precedents). End-to-end runtime
coverage requires a real focused input element; deferred along with
`--cursor-test`.

[^wk6-drag]: WebKitGTK 6.0 implements `send_drag_input` via JS-event
synthesis only — `event.dataTransfer.files` is empty for pages whose
drop handlers read it; coordinate / type discrimination still works.
GTK 3 has the same JS-synthesis path PLUS the
`gtk_main_do_event`-based native primary, which webkit6 lacks. No
`--drag-test` flag in demo-linux6 because the synthesis path's
fidelity is materially lower than GTK 3's native path; a future
`gtk4::GestureDrag`-based upgrade would close the gap.

[^wk6-find]: WebKitGTK 6.0 has no producer-facing find operation; the
underlying `WebViewExt::find_controller` is not surfaced. The producer reports
`find_in_page: Unsupported`.

[^wk6-pdf]: WebKitGTK 6.0 has no producer-facing PDF rendering operation and
reports `pdf_rendering: Unsupported`.

[^gtk-profile]: The producer configures WebKit's cookie manager to persist
SQLite cookies under each producer's data directory. `demo-linux
--profile-test` creates two producers, checks bidirectional cookie isolation,
drops and recreates both, and verifies persistence; passed on T-PC Fedora 44.

[^wk6-profile]: The producer configures its `NetworkSession` cookie manager to
persist SQLite cookies under each producer's host-supplied `data_dir`.
`demo-linux6 --profile-test` checks bidirectional isolation and producer-
recreation persistence; passed on T-PC Fedora 44.

[^wk6-process]: WebKitGTK 6.0 does not register a `web-process-terminated`
recovery handler and reports process recovery unsupported.

[^mac-touch]: WKWebView's pointer API accepts the Touch kind but maps it to
mouse events. Its capability response marks this partial; it does not claim
touch-specific DOM semantics.

[^gtk-touch]: GTK dispatch may produce native pointer events but falls back to
untrusted JavaScript PointerEvents when native dispatch is unavailable. Its
capability response marks this partial.

[^gtk-input]: Fedora 44's headed `demo-linux --input-test` checked the page's
DOM effects for mouse down/up and keyboard down; all arrived as trusted events
through the native GdkEvent path.

[^gtk-find-pdf]: WebKitGTK 4.1 does not expose host-facing find-in-page or PDF
rendering operations; both capability responses report unsupported.

[^win-ime]: WebView2 reports editable focus/change/blur with caret geometry.
`demo-win --ime-bridge-test` exercises the host-owned winit/CDP bridge,
password suppression, multiline geometry, offset/DPI mapping, and cancellation.
This is not full TSF text-store parity or acceptance for multi-pane/offscreen
input. Downstream adapters must preserve the editable-state payload to use that
bridge; Mere currently reduces these events to diagnostic text. See
[the Windows target](../design_docs/2026-05-11_windows_webview2_target.md).

[^win-touch]: On the headed Windows demo, `SendPointerInput` accepted the
touch activate/enter/down/up calls, but the page received no DOM `pointerdown`;
a `pointerup` arrived with pointer ID 2 rather than requested ID 42.
`--touch-test` preserves this as an executable negative probe; the public
capability reports Partial because the native API accepts input but does not
deliver a usable touch sequence in this runtime. This says nothing about
physical touchscreen delivery outside the injected composition path.

[^win-native-input]: The headed `demo-win --scripted` probe checks the actual
DOM effects of `SendMouseInput` (trusted move and wheel events) and the
producer keyboard path (text `abc` reaches the focused input). The keyboard
path uses WebView2 CDP `Input`; this is not a claim about native OS IME, which
remains host-driven.

[^win-drag]: WebView2 exposes the native `DragEnter` / `DragOver` /
`DragLeave` API on the composition controller; see
[`webview2_composition_producer/input.rs`](../scrying/src/webview2_composition_producer/input.rs).
This is the OS drag-drop path, not the synthetic HTML5 DOM-event
injection path that WebKitGTK uses.

[^mac-drag]: WKWebView in scrying's capture-mode is structurally
unable to forward host drag/drop without SPI (`NSDraggingInfo`
synthesis). Overlay-mode hosts get drag/drop for free via AppKit's
responder chain without producer involvement. See
[`wkwebview_producer/trait_impl.rs`](../scrying/src/wkwebview_producer/trait_impl.rs)
around `send_drag_input`.

[^gtk-drag]: WebKitGTK 4.1 implements `send_drag_input` by injecting
HTML5 drag/drop DOM events through the JS message bridge — covered by
the `--drag-test` flag in the demo-linux suite.
