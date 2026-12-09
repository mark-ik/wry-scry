// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

impl WebView2CompositionProducer {
    /// Start a WebView2 PNG preview without waiting; intended for event-loop redraw paths.
    pub fn request_snapshot_png(&mut self) -> Result<(), WebSurfaceError> {
        if self.pending_snapshot.is_some() {
            return Ok(());
        }
        // SAFETY: a null HGLOBAL asks for a fresh stream-owned allocation; the returned
        // IStream is an owned COM reference.
        let stream: IStream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }
            .map_err(platform("CreateStreamOnHGlobal"))?;
        let (tx, rx) = mpsc::channel::<windows::core::Result<()>>();
        let handler =
            webview2_com::CapturePreviewCompletedHandler::create(Box::new(move |result| {
                let _ = tx.send(result);
                Ok(())
            }));
        // SAFETY: the WebView2 interfaces are owned by this producer, which is !Send, so
        // this runs on the UI thread that created them; arguments are live locals.
        unsafe {
            self.webview.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            )
        }
        .map_err(platform("CapturePreview"))?;
        self.pending_snapshot = Some((stream, rx));
        Ok(())
    }

    /// Return a completed preview, or `None` while WebView2 is still producing it.
    pub fn poll_snapshot_png(&mut self) -> Result<Option<Vec<u8>>, WebSurfaceError> {
        let Some((_, receiver)) = self.pending_snapshot.as_ref() else {
            return Ok(None);
        };
        match receiver.try_recv() {
            Ok(result) => {
                if let Err(error) = result {
                    self.pending_snapshot = None;
                    return Err(platform("CapturePreview completion")(error));
                }
            },
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending_snapshot = None;
                return Err(WebSurfaceError::Platform(
                    "CapturePreview completion channel closed unexpectedly".into(),
                ));
            },
        }
        let (stream, _) = self.pending_snapshot.take().expect("snapshot exists");
        let bytes = read_snapshot_stream(&stream)?;
        Ok(Some(bytes))
    }
}
