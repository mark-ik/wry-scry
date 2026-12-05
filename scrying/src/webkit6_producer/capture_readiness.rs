// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Bounded readiness classification for the first GTK 4 snapshot.

use std::time::{Duration, Instant};

use webkit6::{SnapshotError, glib};

pub(super) fn is_initial_create_pending(
    error: &glib::Error,
    has_frame: bool,
    requested_at: Option<Instant>,
    now: Instant,
    timeout: Duration,
) -> bool {
    error.matches(SnapshotError::Create)
        && !has_frame
        && requested_at
            .and_then(|started| now.checked_duration_since(started))
            .is_some_and(|elapsed| elapsed < timeout)
}

#[cfg(test)]
mod tests {
    use super::is_initial_create_pending;
    use std::time::{Duration, Instant};
    use webkit6::{SnapshotError, glib};

    #[test]
    fn initial_create_error_is_pending_only_before_first_frame_and_timeout() {
        let now = Instant::now();
        let timeout = Duration::from_secs(2);
        let create_error = glib::Error::new(SnapshotError::Create, "not drawable yet");
        assert!(is_initial_create_pending(
            &create_error,
            false,
            Some(now),
            now + Duration::from_millis(1),
            timeout,
        ));
        assert!(!is_initial_create_pending(
            &create_error,
            false,
            Some(now),
            now + timeout,
            timeout,
        ));
        assert!(!is_initial_create_pending(
            &create_error,
            true,
            Some(now),
            now,
            timeout,
        ));

        let unrelated_error =
            glib::Error::new(webkit6::gio::IOErrorEnum::Failed, "permanent failure");
        assert!(!is_initial_create_pending(
            &unrelated_error,
            false,
            Some(now),
            now,
            timeout,
        ));
    }
}
