# Changelog

## 0.7.4 (unreleased)

0.7.3 broke semver: it added a variant to the exhaustive `WebSurfaceError`
and five public fields to `WebSurfaceFeatureCapabilities`, so 0.7.x code that
matched every error or built that struct field by field stopped compiling.
0.7.4 restores 0.7.2's shape for both types and keeps 0.7.3's transfer work:

- An unsupported transfer request returns
  `WebSurfaceError::Interop(InteropError::ProducerTransferUnsupported { .. })`
  instead of the removed `WebSurfaceError::UnsupportedTransfer`.
- Touch input, find-in-page, PDF rendering, profile isolation and process
  recovery move to the new `WebSurfaceExtendedFeatures`, returned by the new
  `WebSurfaceProducer::extended_features` (default: all unsupported).

0.8.0 carries the 0.7.3 API with those types marked `#[non_exhaustive]`.

## 0.7.3 (2026-12-06)

Frame transfer policy (`FrameTransfer::{PreferGpu, GpuOnly, CpuOnly}`) on every
producer and importer. Semver-incompatible with 0.7.2; use 0.7.4 or 0.8.0.
