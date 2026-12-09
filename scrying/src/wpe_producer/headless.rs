// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Headless WPE display + WebView construction (Phase 4c.2).
//!
//! Constructs a self-owned `WPEDisplayHeadless` and a `WebKitWebView` bound
//! to it through the wpe-webkit builder's construct properties.
//!
//! An ephemeral `WebKitNetworkSession` is supplied at construction time so
//! WebKit does not auto-create a persistent on-disk `WebsiteDataStore` whose
//! destructor asserts during process teardown (`atexit`).
//!
//! ## Runtime test isolation
//!
//! Standing up a headless `WPEDisplay` + `WebKitWebView` initializes
//! process-global WebKit state. A 2026-12-05 native probe constructed two
//! producers in one process, independently navigated them, and received a
//! DMABUF frame from each. Pixel equality, repeated construct/drop behavior,
//! and more than two concurrent producers remain unqualified. Keep runtime
//! cases in separate `tests/` integration targets so their WebKit state and
//! teardown stay isolated.

use std::collections::HashMap;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use glib::prelude::*;
use glib::translate::from_glib_full;
use wpe_platform::{BufferDMABuf, BufferExt, BufferSHM, PixelFormat};
use wpe_webkit::{NetworkSession, WebContext, WebView, WebViewExt};

use super::ffi;
use crate::native_frame::{DmaBufImage, DmaBufPlane, SyncMechanism};
use crate::{UrlSchemeHandlerFn, WebSurfaceError};

/// Deadline-bounded glib MainContext pump.
///
/// Iterates the supplied `ctx` non-blockingly until `cond` returns true or the
/// deadline elapses. Mirrors the GTK/WebKit6 producers' helpers; small sleep
/// between iterations keeps this off a hot spin while still being responsive
/// to incoming WPE callbacks.
#[allow(dead_code)]
pub(super) fn pump_until(
    ctx: &glib::MainContext,
    deadline: Instant,
    mut cond: impl FnMut() -> bool,
) -> Result<(), WebSurfaceError> {
    while !cond() {
        if Instant::now() >= deadline {
            return Err(WebSurfaceError::NotReady(
                "WPE main-loop pump deadline exceeded",
            ));
        }
        ctx.iteration(false); // process pending events, non-blocking
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// Construct a headless `WPEDisplay` and a `WebKitWebView` bound to it, and
/// return the WebView with its `WPEView`.
///
/// An ephemeral network session keeps WebKit from creating a persistent
/// default `WebsiteDataStore`, whose destructor asserts during `atexit`.
/// `url_schemes` are registered on a fresh `WebContext` before the WebView is
/// built, so the very first navigation can already resolve custom schemes.
pub(super) fn build_producer_view(
    url_schemes: HashMap<String, UrlSchemeHandlerFn>,
) -> Result<(WebView, wpe_platform::View), WebSurfaceError> {
    // SAFETY: takes no arguments and returns a transfer-full display or null.
    let raw_display = unsafe { ffi::wpe_display_headless_new() };
    if raw_display.is_null() {
        return Err(WebSurfaceError::Platform(
            "wpe_display_headless_new() returned null; no headless WPE display available".into(),
        ));
    }
    // SAFETY: `raw_display` is a non-null transfer-full WPEDisplay, adopted once.
    let display: wpe_platform::Display = unsafe { from_glib_full(raw_display) };

    let context = WebContext::new();
    if !url_schemes.is_empty() {
        super::scheme_handler::register_all(&context, url_schemes);
    }
    let webview = WebView::builder()
        .display(&display)
        .network_session(&NetworkSession::new_ephemeral())
        .web_context(&context)
        .build();

    if webview.display().as_ref() != Some(&display) {
        return Err(WebSurfaceError::Platform(
            "WebView did not bind to the headless display".into(),
        ));
    }
    let view = webview
        .wpe_view()
        .ok_or_else(|| WebSurfaceError::Platform("WebView exposed no WPEView".into()))?;
    Ok((webview, view))
}

/// Convert a rendered `WPEBufferDMABuf` into a producer-owned [`DmaBufImage`]
/// by duplicating each plane fd, so the imported texture owns descriptors
/// independent of WPE's buffer pool.
fn dmabuf_to_image(dmabuf: &BufferDMABuf) -> Option<DmaBufImage> {
    let (width, height) = (dmabuf.width(), dmabuf.height());
    if width <= 0 || height <= 0 || dmabuf.n_planes() == 0 {
        return None;
    }
    let source_planes = (0..dmabuf.n_planes())
        .map(|i| (dmabuf.fd(i), dmabuf.offset(i), dmabuf.stride(i)))
        .collect::<Vec<_>>();
    let (buffers, planes) = duplicate_plane_fds(source_planes, |fd| {
        if fd < 0 {
            return None;
        }
        // SAFETY: `fd` is a live plane descriptor the WPE buffer owns while
        // `dmabuf` is borrowed for this call.
        unsafe { BorrowedFd::borrow_raw(fd) }
            .try_clone_to_owned()
            .ok()
    })?;
    DmaBufImage::from_owned_buffers(
        dpi::PhysicalSize::new(width as u32, height as u32),
        // WPE's default headless buffer is BGRA.
        wgpu::TextureFormat::Bgra8UnormSrgb,
        dmabuf.format(),
        dmabuf.modifier(),
        buffers,
        planes,
        0, // assigned on submit
        SyncMechanism::None,
        None,
    )
    .ok()
}

/// Duplicate a set of borrowed DMABUF plane descriptors into a new owned
/// descriptor table and index-only plane metadata. Each duplicate is an
/// [`OwnedFd`] from the start, so a later failure closes the earlier ones.
fn duplicate_plane_fds(
    source_planes: impl IntoIterator<Item = (i32, u32, u32)>,
    mut duplicate: impl FnMut(i32) -> Option<OwnedFd>,
) -> Option<(Vec<OwnedFd>, Vec<DmaBufPlane>)> {
    let mut buffers = Vec::new();
    let mut planes = Vec::new();
    for (buffer_index, (source_fd, offset, stride)) in source_planes.into_iter().enumerate() {
        buffers.push(duplicate(source_fd)?);
        planes.push(DmaBufPlane::new(buffer_index, offset, stride));
    }
    Some((buffers, planes))
}

/// Connect the `WPEView::buffer-rendered` frame seam.
///
/// The closure duplicates native plane fds and retains one reference to the
/// current WPE buffer for a synchronous CPU fallback. WPE's headless view owns
/// buffer-release notification and releases the previous committed buffer
/// before delivering the next `buffer-rendered` callback; Scry never calls
/// `wpe_view_buffer_released` itself.
pub(super) fn connect_buffer_rendered(view: &wpe_platform::View, sink: super::producer::FrameSink) {
    use std::sync::atomic::Ordering;
    use wpe_platform::ViewExt;

    view.connect_buffer_rendered(move |_view, buffer| {
        if sink.cpu_requested.load(Ordering::Acquire) {
            sink.pending_wpe_buffer.borrow_mut().take();
            match buffer_to_cpu_frame(buffer) {
                Ok(frame) => sink.submit_cpu(frame),
                Err(error) => sink.submit_cpu_error(error),
            }
            return;
        }

        let dmabuf = buffer.downcast_ref::<BufferDMABuf>();
        if dmabuf.is_none() && !buffer.is::<BufferSHM>() {
            sink.pending_wpe_buffer.borrow_mut().take();
            return;
        }
        let image = dmabuf.and_then(dmabuf_to_image);
        let generation = sink.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *sink.pending_wpe_buffer.borrow_mut() = Some(super::producer::PendingWpeBuffer {
            buffer: buffer.clone(),
            generation,
            has_native_frame: image.is_some(),
        });

        if let Some(mut image) = image {
            image.set_generation(generation);
            sink.submit(image);
        }
    });
}

/// Copy one readable current WPE buffer into tightly packed RGBA. WPE 2.54's
/// pixel API supports GBM-backed ARGB/XRGB DMABUFs and ARGB SHM buffers;
/// unsupported builds/formats return a runtime error.
pub(super) fn buffer_to_cpu_frame(
    buffer: &wpe_platform::Buffer,
) -> Result<super::producer::CpuFrame, String> {
    let (width, height) = (buffer.width(), buffer.height());
    if width <= 0 || height <= 0 {
        return Err(format!(
            "WPE buffer has invalid dimensions {width}x{height}"
        ));
    }
    // DRM_FORMAT_ARGB8888 and DRM_FORMAT_XRGB8888 as DRM FourCC values.
    const DRM_FORMAT_ARGB8888: u32 = 0x3432_5241;
    const DRM_FORMAT_XRGB8888: u32 = 0x3432_5258;
    let opaque_alpha = if let Some(dmabuf) = buffer.downcast_ref::<BufferDMABuf>() {
        match dmabuf.format() {
            DRM_FORMAT_ARGB8888 => false,
            DRM_FORMAT_XRGB8888 => true,
            other => return Err(format!("WPE DMABUF FourCC {other:#x} is not CPU-readable")),
        }
    } else if let Some(shm) = buffer.downcast_ref::<BufferSHM>() {
        let format = shm.format();
        if format != PixelFormat::Argb8888 {
            return Err(format!("WPE SHM format {format:?} is not CPU-readable"));
        }
        false
    } else {
        return Err("WPE buffer type has no CPU pixel import implementation".into());
    };

    let bytes = buffer
        .import_to_pixels()
        .map_err(|error| error.message().to_owned())?;
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "WPE pixel dimensions overflow host address space".to_string())?;
    if bytes.len() != expected {
        return Err(format!(
            "WPE pixel import returned {} bytes, expected {expected}",
            bytes.len()
        ));
    }
    let mut rgba = vec![0; expected];
    for (src, dst) in bytes.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        // ARGB8888/XRGB8888 are little-endian BGRA/BGRX byte order.
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = if opaque_alpha { 255 } else { src[3] };
    }
    let pixels = image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| "WPE CPU pixel dimensions did not match the returned data".to_string())?;
    Ok(super::producer::CpuFrame {
        size: dpi::PhysicalSize::new(width as u32, height as u32),
        pixels,
        generation: 0,
    })
}

/// Snapshot the retained current buffer without pumping the GLib context.
/// This must run synchronously after a native import failure, before the host
/// can pump a later `buffer-rendered` event that advances WPE's committed
/// buffer. The retained reference is dropped after the pixel copy; release
/// notification remains owned by the WPE headless view.
pub(super) fn take_retained_buffer_cpu_frame(
    sink: &super::producer::FrameSink,
) -> Option<Result<super::producer::CpuFrame, String>> {
    let pending = sink.pending_wpe_buffer.borrow_mut().take()?;
    Some(buffer_to_cpu_frame(&pending.buffer))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    #[test]
    fn partial_duplicate_failure_closes_earlier_descriptors() {
        use std::os::fd::{AsFd, AsRawFd};
        let _fd_lock = crate::lock_fd_table();
        let (read, _write) = std::io::pipe().expect("pipe");
        let read: std::os::fd::OwnedFd = read.into();
        let first_duplicate = Cell::new(-1);
        let calls = Cell::new(0);
        let source = read.as_raw_fd();
        let result = super::duplicate_plane_fds(vec![(source, 0, 16), (source, 16, 16)], |_| {
            let call = calls.get();
            calls.set(call + 1);
            if call == 0 {
                let duplicated = read.as_fd().try_clone_to_owned().ok()?;
                first_duplicate.set(duplicated.as_raw_fd());
                Some(duplicated)
            } else {
                None
            }
        });

        assert!(result.is_none());
        assert!(first_duplicate.get() >= 0);
        assert_eq!(
            // SAFETY: F_GETFD only queries the descriptor table.
            unsafe { libc::fcntl(first_duplicate.get(), libc::F_GETFD) },
            -1,
            "the first successful duplicate must close after the next dup fails"
        );
    }

    /// End-to-end runtime smoke for 4c.3: construct a headless producer,
    /// navigate to an inline page, assert load completes, acquire a real
    /// `DmaBufImage`, then verify that the fixed-size headless backend rejects
    /// resize rather than reporting a size it did not apply.
    ///
    /// Keep this WPE runtime case isolated until repeated construct/drop and
    /// cross-view behavior have dedicated coverage (see module doc).
    #[test]
    #[ignore = "needs a headless WPE display (GPU + Wayland); run manually"]
    fn navigate_resize_and_render() {
        use crate::native_frame::{NativeFrame, SyncMechanism};
        use crate::wpe_producer::{WpeProducer, WpeProducerConfig};
        use crate::{NavigationEvent, WebSurfaceFrame, WebSurfaceProducer};
        use dpi::PhysicalSize;

        let config = WpeProducerConfig::new(PhysicalSize::new(256, 256), std::env::temp_dir());
        let mut producer = WpeProducer::new(config).expect("construct headless producer");

        // --- 1. Navigate + assert first frame ---
        producer
            .navigate_to_string(
                "<body style='margin:0;background:#1e90ff'></body>",
                std::time::Duration::from_secs(5),
            )
            .expect("navigate_to_string");

        // Drain navigation events so poll_navigation_event paths are exercised.
        let mut nav_events = Vec::new();
        while let Some(e) = producer.poll_navigation_event() {
            nav_events.push(e);
        }
        assert!(
            nav_events
                .iter()
                .any(|e| matches!(e, NavigationEvent::Completed { success: true, .. })),
            "expected a successful Completed event; got {:?}",
            nav_events
        );

        // The buffer-rendered seam may fire just after load-changed FINISHED;
        // pump up to 5s for the first frame to materialize on the producer.
        {
            let ctx = producer.handles.main_context.clone();
            let pending = producer.pending_frame.clone();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            super::pump_until(&ctx, deadline, || {
                pending.lock().map(|s| s.is_some()).unwrap_or(false)
            })
            .expect("a first frame should arrive within 5s of navigate completion");
        }

        let frame_1 = producer
            .acquire_frame()
            .expect("first frame after navigate");
        let WebSurfaceFrame::Native(NativeFrame::DmaBufImage(img1)) = frame_1 else {
            panic!("expected a DMABUF frame");
        };
        assert!(
            img1.size.width > 0 && img1.size.height > 0,
            "non-zero size 1"
        );
        assert!(!img1.planes().is_empty(), "at least one plane");
        assert!(img1.buffer_count() > 0, "owned descriptor buffer present");
        assert_eq!(img1.producer_sync, SyncMechanism::None);
        eprintln!(
            "smoke#1 (post-nav): {}x{} fourcc=0x{:08x} mod=0x{:016x} planes={}",
            img1.size.width,
            img1.size.height,
            img1.drm_format,
            img1.drm_modifier,
            img1.planes().len()
        );

        // --- 2. Resize honesty ---
        let requested = PhysicalSize::new(512, 384);
        assert!(matches!(
            producer.resize(requested),
            Err(crate::WebSurfaceError::Unsupported(_))
        ));
    }
}
