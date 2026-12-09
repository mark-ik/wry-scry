// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Cursor-shape reporting via `WebKitWebView::mouse-target-changed`.
//!
//! Port of `webkitgtk_producer/cursor.rs` — WPEWebKit 2.52.3 exposes
//! the same `mouse-target-changed` signal + `WebKitHitTestResult`
//! context bitmask as WebKitGTK, so the precedent transfers
//! verbatim. We connect the signal on the WebView, extract the
//! context flags, map them through [`shape_from_hit_test`] to the
//! cross-platform [`crate::CursorShape`] enum, and stash the result
//! in the producer's slot for `poll_cursor_shape` to drain.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::CursorShape;

use super::producer::WpeProducer;

// WebKit hit-test context bitmask values — verified against
// /usr/include/wpe-webkit-2.0/wpe/WebKitHitTestResult.h. Identical to
// the WebKitGTK header constants the GTK precedent copies; kept here
// (rather than re-exported from `webkitgtk_producer::cursor`) because
// that module is gated on `target_os = "linux"` + webkit2gtk and we
// don't want a cross-producer dependency.
const HIT_TEST_CONTEXT_DOCUMENT: u32 = 1 << 1;
const HIT_TEST_CONTEXT_LINK: u32 = 1 << 2;
const HIT_TEST_CONTEXT_IMAGE: u32 = 1 << 3;
const HIT_TEST_CONTEXT_MEDIA: u32 = 1 << 4;
const HIT_TEST_CONTEXT_EDITABLE: u32 = 1 << 5;
const HIT_TEST_CONTEXT_SCROLLBAR: u32 = 1 << 6;
const HIT_TEST_CONTEXT_SELECTION: u32 = 1 << 7;

/// Connect `mouse-target-changed` on the WebView and route the
/// translated [`CursorShape`] into `cursor_slot`. De-duplicates by
/// remembering the last raw context bitmask so a stream of moves
/// over the same element doesn't churn the slot.
pub(super) fn install(
    webview: &wpe_webkit::WebView,
    cursor_slot: &Rc<RefCell<Option<CursorShape>>>,
) {
    use wpe_webkit::WebViewExt;

    let slot = cursor_slot.clone();
    let last = Rc::new(Cell::new(0u32));
    webview.connect_mouse_target_changed(move |_view, hit, _modifiers| {
        let context = hit.context();
        if context == last.get() {
            return;
        }
        last.set(context);
        *slot.borrow_mut() = Some(shape_from_hit_test(context));
    });
}

impl WpeProducer {
    /// Pump the producer's main context until a cursor shape matching
    /// `predicate` lands in the slot, or `timeout` elapses. Mirrors
    /// the GTK precedent — useful for runtime smokes that need to
    /// assert on a specific shape after a synthesized mouse-move.
    /// Non-blocking hosts should use the trait-level
    /// `poll_cursor_shape` instead.
    #[cfg(feature = "wpe")]
    pub fn wait_for_cursor_shape<F: Fn(&CursorShape) -> bool>(
        &self,
        timeout: Duration,
        predicate: F,
    ) -> Option<CursorShape> {
        let ctx = &self.handles.main_context;
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(shape) = self.cursor_shape.borrow_mut().take() {
                if predicate(&shape) {
                    return Some(shape);
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            ctx.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Map a `WebKitHitTestResultContext` bitmask to a [`CursorShape`].
/// Precedence order: editable > link > scrollbar > selection >
/// image/media > document. Mirrors the GTK precedent — the
/// WebKitHitTestResult context bits are identical across GTK and
/// WPE backends of WebKit2.
pub(super) fn shape_from_hit_test(context: u32) -> CursorShape {
    if context & HIT_TEST_CONTEXT_EDITABLE != 0 {
        CursorShape::Text
    } else if context & HIT_TEST_CONTEXT_LINK != 0 {
        CursorShape::Pointer
    } else if context & HIT_TEST_CONTEXT_SCROLLBAR != 0 {
        CursorShape::Default
    } else if context & HIT_TEST_CONTEXT_SELECTION != 0 {
        CursorShape::Text
    } else if context & (HIT_TEST_CONTEXT_IMAGE | HIT_TEST_CONTEXT_MEDIA) != 0 {
        CursorShape::Default
    } else if context & HIT_TEST_CONTEXT_DOCUMENT != 0 {
        CursorShape::Default
    } else {
        CursorShape::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editable_wins_over_link() {
        let ctx = HIT_TEST_CONTEXT_EDITABLE | HIT_TEST_CONTEXT_LINK;
        assert_eq!(shape_from_hit_test(ctx), CursorShape::Text);
    }

    #[test]
    fn link_maps_to_pointer() {
        assert_eq!(
            shape_from_hit_test(HIT_TEST_CONTEXT_LINK),
            CursorShape::Pointer
        );
    }

    #[test]
    fn selection_maps_to_text() {
        assert_eq!(
            shape_from_hit_test(HIT_TEST_CONTEXT_SELECTION),
            CursorShape::Text
        );
    }

    #[test]
    fn bare_document_maps_to_default() {
        assert_eq!(
            shape_from_hit_test(HIT_TEST_CONTEXT_DOCUMENT),
            CursorShape::Default
        );
    }

    #[test]
    fn empty_bitmask_maps_to_default() {
        assert_eq!(shape_from_hit_test(0), CursorShape::Default);
    }

    #[test]
    fn image_maps_to_default_over_document() {
        let ctx = HIT_TEST_CONTEXT_IMAGE | HIT_TEST_CONTEXT_DOCUMENT;
        assert_eq!(shape_from_hit_test(ctx), CursorShape::Default);
    }
}
