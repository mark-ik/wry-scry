// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! The one WPE symbol the generated bindings lack: the headless display
//! constructor, exported by libWPEWebKit-2.0 alongside WPEPlatform.

unsafe extern "C" {
    /// Returns a transfer-full `WPEDisplay` with no compositor surface, or null.
    pub fn wpe_display_headless_new() -> *mut wpe_platform::ffi::WPEDisplay;
}
