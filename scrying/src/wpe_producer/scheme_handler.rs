// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Custom URL scheme handlers for the WPE producer.
//!
//! Port of `webkitgtk_producer/scheme_handler.rs`. Each registered
//! `(scheme, handler)` pair routes page-side fetches of `<scheme>://...`
//! through the host's closure, which returns a
//! [`UrlSchemeResponse`](crate::UrlSchemeResponse) (mime type, headers,
//! body). The body is served from a `GMemoryInputStream` over the bytes.
//!
//! The WebContext owns each registered closure and drops it when the
//! context is finalized, which happens when the producer's WebView drops.

use std::collections::HashMap;

use soup::{MessageHeaders, MessageHeadersType};
use wpe_webkit::{URISchemeRequest, URISchemeResponse, WebContext};

use crate::{UrlSchemeHandlerFn, UrlSchemeResponse};

/// Register each `(scheme, handler)` pair on `context`. Called before the
/// `WebView` is built so the very first navigation can already resolve
/// custom-scheme URIs.
pub(crate) fn register_all(context: &WebContext, schemes: HashMap<String, UrlSchemeHandlerFn>) {
    for (scheme, handler) in schemes {
        let fallback_uri = format!("{scheme}:");
        context.register_uri_scheme(&scheme, move |request| {
            handle_request(request, &fallback_uri, &handler);
        });
    }
}

fn handle_request(request: &URISchemeRequest, fallback_uri: &str, handler: &UrlSchemeHandlerFn) {
    let uri = request
        .uri()
        .map(String::from)
        .unwrap_or_else(|| fallback_uri.to_owned());

    // The host handler may run arbitrary code; the UrlSchemeHandlerFn
    // contract asks handlers to return rather than panic.
    let response: UrlSchemeResponse = handler(&uri);

    let body_len = response.body.len() as i64;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(response.body));
    let scheme_response = URISchemeResponse::new(&stream, body_len);
    scheme_response.set_content_type(&response.mime_type);
    if !response.headers.is_empty() {
        let headers = MessageHeaders::new(MessageHeadersType::Response);
        for (name, value) in &response.headers {
            headers.append(name, value);
        }
        scheme_response.set_http_headers(headers);
    }
    request.finish_with_response(&scheme_response);
}
