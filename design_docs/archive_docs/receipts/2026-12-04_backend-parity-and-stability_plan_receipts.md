# Backend parity and stability receipts

## 2026-12-04 — Windows WebView2 ten-minute stress

- Command: `python3 scripts/leak_stress.py --report C:\Users\mark_\Code\testing\wgpu-scry\webview2-stress-20261204.json -- C:\t\cargo-targets\wgpu-scry\debug\demo-win.exe --stress-test`
- Duration: 600,017 ms from the first acquired frame.
- Frames: 3,272, increasing through the final heartbeat; exit code 0.
- Process tree: seven observable processes; no access-denied samples.
- Minute-2 vs final-minute median: +3,213,312 private bytes, +9,029,632 RSS
  bytes, −60 handles.
- Result: bounded ten-minute gate passed. The deltas are recorded as measured
  trend and do not establish universal leak freedom.
- Machine-local sampler JSON: `Code/testing/wgpu-scry/webview2-stress-20261204.json`.

## 2026-12-04 — Apple Silicon ScreenCaptureKit ten-minute stress

- Machine: iMac-M4, macOS 26.5.1 arm64; headed app hosted from its stable
  LaunchServices bundle with Screen Recording permission.
- Result: `SCRY_STRESS_DONE frames=34486 elapsed_ms=600013`; sampler status
  `completed`, exit code 0, 118 process-tree samples.
- After-warmup vs last-minute trend: summed observable-tree RSS decreased by
  1,179,648 bytes (101,924,864 to 100,745,216); open fds stayed at 16.
- Scope: demo and observable descendants; OS-brokered processes outside the
  tree are excluded. This records the measured run, not universal leak freedom.
- Machine-local sampler JSON and app log:
  `Code/testing/wgpu-scry/sck-stress-m4-20261204-b.json` and `.log`.

## 2026-12-04 — wgpu 31 opt-in Windows compile

- `cargo check -p scrying --no-default-features --features wgpu-31` passed
  on Windows with `wgpu`/`wgpu-hal` 31.0.1 and local `grafting` 0.6.3.
- Graft was injected only with a command-scoped crates.io patch to its local
  checkout; Scry's committed dependency remains registry-only. This checks
  the opt-in type row and does not change the workspace default from wgpu 30.

## 2026-12-05 — Fedora 44 GTK 4.1 ten-minute stress

- Machine: T-PC, Fedora 44, AMD Radeon Renoir/RADV, headed Wayland session.
- Result: `SCRY_STRESS_DONE frames=2385 elapsed_ms=600165`; sampler completed,
  exit code 0, no denied samples.
- Observable-tree RSS rose 8,560,640 bytes between after-warmup and last-minute
  medians; handles/fds remained at 86. This is a measured trend, not a general
  leak-free claim.
- Profile runtime probe passed: two producers could not read each other's
  cookies, and each producer's cookie survived drop/recreation.
- Machine-local evidence: `Code/testing/wgpu-scry/gtk41-stress-20261204.json`
  and `scry-profile-gtk41-20261204-retry1.log`.
- `demo-linux --input-test` also passed: mouse down/up and keydown arrived in
  the DOM as trusted events through native GdkEvent dispatch. Log:
  `Code/testing/wgpu-scry/scry-input-gtk41-20261205.log`.

## 2026-12-05 — Fedora 44 GTK 6.0 ten-minute stress and input

- Result: `SCRY_STRESS_DONE frames=2377 elapsed_ms=600201`; sampler completed,
  exit code 0, no denied samples.
- Observable-tree RSS rose 9,224,192 bytes between after-warmup and last-minute
  medians; handles/fds remained at 139.
- `demo-linux6 --profile-test` passed bidirectional cookie isolation and
  producer-recreation persistence. `--input-test` passed DOM effect checks for
  mousedown, mouseup and keydown; all were explicitly `isTrusted=false` through
  the JS-synthesis path.
- Machine-local evidence: `Code/testing/wgpu-scry/gtk6-stress-20261205.json`,
  `scry-profile-gtk6-20261204-retry1.log`, and
  `scry-input-gtk6-20261205.log`.

## 2026-12-05 — Fedora 44 WPE ten-minute stress

- Result: `SCRY_STRESS_DONE frames=2383 elapsed_ms=600150`; sampler completed,
  exit code 0, no denied samples.
- Observable-tree RSS rose 6,483,968 bytes between after-warmup and last-minute
  medians; handles/fds remained at 121.
- Native `--probe-only` printed the public capability response: touch, profile
  isolation, process recovery, accessibility, page capture, popups and find
  are unsupported; pointer and IME are partial. WPE profile non-persistence is
  explained by its ephemeral `NetworkSession`.
- Machine-local evidence: `Code/testing/wgpu-scry/wpe-stress-20261205.json`.
