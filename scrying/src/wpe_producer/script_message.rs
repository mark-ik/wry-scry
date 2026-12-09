// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! JS messaging bridge for the WPE producer.
//!
//! Port of `webkitgtk_producer/script_message.rs`. Foundation for
//! IME observability (4c.5.e) and any future page↔host message
//! protocol. The page side uses the `window.chrome.webview` shim
//! we inject (`postMessage`/`addEventListener('message',...)`),
//! mirroring the Windows + macOS producers' conventions; the host
//! side drains via `poll_web_message` (trait method) or pumps via
//! `wait_for_web_message` (inherent — both land in Task 4 of this
//! plan).
//!
//! Task 2 of the 4c.5.a plan: this file ships `SCRY_HANDLER_NAME`,
//! the `CHROME_WEBVIEW_SHIM` JS, `escape_for_js`, and a stub
//! `install()` that registers the handler + adds the shim but
//! does NOT wire the signal closure yet (Task 3 does that, where
//! the empirical JSCValue→String extraction lives).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::producer::{WebSurfaceEventQueue, WpeProducer};
use crate::{WebRequestId, WebSurfaceError, WebSurfaceEvent};

/// Handler name registered with `register_script_message_handler` and
/// used on the page side as
/// `window.webkit.messageHandlers.scry.postMessage(...)`.
pub(super) const SCRY_HANDLER_NAME: &str = "scry";

/// `window.chrome.webview` JS shim — mirrors the Windows + macOS
/// producers' `chrome.webview.postMessage` / `addEventListener('message',
/// cb)` surface so page code is portable across all three. Verbatim
/// copy from the GTK precedent.
pub(super) const CHROME_WEBVIEW_SHIM: &str = r#"
(function() {
    if (window.chrome && window.chrome.webview && window.chrome.webview.__scryInstalled) {
        return;
    }
    var listeners = new Set();
    window.chrome = window.chrome || {};
    window.chrome.webview = {
        __scryInstalled: true,
        postMessage: function(msg) {
            window.webkit.messageHandlers.scry.postMessage(String(msg));
        },
        addEventListener: function(type, cb) {
            if (type === 'message') { listeners.add(cb); }
        },
        removeEventListener: function(type, cb) {
            if (type === 'message') { listeners.delete(cb); }
        },
        __scryDispatch: function(data) {
            listeners.forEach(function(cb) {
                try { cb({ data: data }); } catch (e) {}
            });
        }
    };
})();
"#;

/// Escape a string for embedding inside a double-quoted JS literal.
/// Same escape rules as JSON strings — sufficient for the
/// `__scryDispatch(...)` payload `post_web_message` builds. Verbatim
/// from the GTK precedent.
pub(super) fn escape_for_js(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            },
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Keep the legacy message poller and the authoritative event stream in
/// lockstep at the callback boundary. The ordered queue is the source of
/// truth for new callers; the legacy queue remains a compatibility mirror.
fn enqueue_page_message(
    legacy: &Rc<RefCell<VecDeque<String>>>,
    ordered: &WebSurfaceEventQueue,
    message: String,
) {
    legacy.borrow_mut().push_back(message.clone());
    ordered
        .borrow_mut()
        .push_back(WebSurfaceEvent::WebMessage(message));
}

/// Evaluate `script` and queue its JSON-shaped result as a `ScriptCompleted`
/// event. The async operation keeps the WebView alive until it completes.
pub(super) fn request_script_result(
    producer: &WpeProducer,
    id: WebRequestId,
    script: &str,
) -> Result<(), WebSurfaceError> {
    // Normalize to WebView2's JSON-shaped result. Returning the string
    // produced by JSON.stringify also avoids backend-specific JSCValue
    // coercion for strings, objects, and undefined.
    let script = format!(
        "(() => {{ const value = (0, eval)({}); const json = JSON.stringify(value); return json === undefined ? 'null' : json; }})()",
        escape_for_js(script)
    );
    let ordered = producer.web_surface_events.clone();
    wpe_webkit::WebViewExt::evaluate_javascript(
        &producer.handles.webview,
        &script,
        None,
        None,
        None::<&gio::Cancellable>,
        move |result| {
            let completion = match result {
                Err(error) => Err(error.message().to_owned()),
                // WebKit returns a value even when the script threw. Check its
                // context's exception first so a thrown error stays an error
                // rather than its display text passing as a successful result.
                Ok(value) => match value.context().and_then(|context| context.exception()) {
                    Some(exception) => Err(exception
                        .message()
                        .map(String::from)
                        .unwrap_or_else(|| "WPE JavaScript evaluation raised an exception".into())),
                    None => Ok(value.to_str().into()),
                },
            };
            ordered
                .borrow_mut()
                .push_back(WebSurfaceEvent::ScriptCompleted {
                    id,
                    result: completion,
                });
        },
    );
    Ok(())
}

/// Register the `scry` script-message handler on the WebView's
/// auto-created `WebKitUserContentManager`, wire the signal closure that
/// drains incoming page messages into `queue`, and inject the
/// `chrome.webview` shim.
///
/// Connect ordering matters: per the WebKit doc on
/// `register_script_message_handler`, "to avoid race conditions between
/// registering the handler name, and starting to receive the signals,
/// it is recommended to connect to the signal *before* registering the
/// handler name". We follow that order here.
///
pub(super) fn install(
    webview: &wpe_webkit::WebView,
    queue: Rc<RefCell<VecDeque<String>>>,
    ordered_events: WebSurfaceEventQueue,
) {
    use wpe_webkit::{UserContentInjectedFrames, UserScript, UserScriptInjectionTime, WebViewExt};

    let ucm = webview
        .user_content_manager()
        .expect("WebKitWebView auto-creates a default UserContentManager");

    // 1. Connect first (per WebKit doc race-condition guidance). The shim's
    //    `postMessage(String(msg))` always sends a JS string.
    ucm.connect_script_message_received(Some(SCRY_HANDLER_NAME), move |_ucm, value| {
        enqueue_page_message(&queue, &ordered_events, value.to_str().into());
    });

    // 2. Register the "scry" handler in the default world. WebKit starts
    //    emitting the signal after this returns.
    let registered = ucm.register_script_message_handler(SCRY_HANDLER_NAME, None);
    debug_assert!(
        registered,
        "scry handler name collision on a freshly-created UCM is impossible",
    );

    // 3. Inject the chrome.webview shim at document-start, in all frames.
    ucm.add_script(&UserScript::new(
        CHROME_WEBVIEW_SHIM,
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_plain_ascii() {
        assert_eq!(escape_for_js("hello"), "\"hello\"");
    }

    #[test]
    fn escape_double_quote() {
        assert_eq!(escape_for_js("a\"b"), r#""a\"b""#);
    }

    #[test]
    fn escape_newline() {
        assert_eq!(escape_for_js("a\nb"), r#""a\nb""#);
    }

    #[test]
    fn escape_control_byte() {
        // \x01 is a control byte below 0x20 — must hex-escape.
        assert_eq!(escape_for_js("\x01"), "\"\\u0001\"");
    }

    #[test]
    fn escape_empty_string() {
        assert_eq!(escape_for_js(""), "\"\"");
    }

    #[test]
    fn page_message_is_mirrored_without_changing_ordered_payload() {
        let legacy = Rc::new(RefCell::new(VecDeque::new()));
        let ordered = Rc::new(RefCell::new(VecDeque::new()));
        enqueue_page_message(&legacy, &ordered, "from-page".into());

        assert_eq!(
            legacy.borrow_mut().pop_front().as_deref(),
            Some("from-page")
        );
        assert!(matches!(
            ordered.borrow_mut().pop_front(),
            Some(WebSurfaceEvent::WebMessage(message)) if message == "from-page"
        ));
    }
}
