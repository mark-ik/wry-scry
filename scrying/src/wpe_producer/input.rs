// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Input forwarding (keyboard + pointer + scroll) for the WPE producer.
//!
//! Translates scrying's `KeyboardInput` / `MouseInput` / `PointerInput`
//! into WPE events and dispatches them on the view. Touch / drag / IME / pen-pressure /
//! cursor-shape are explicitly deferred (see the 4c.4 spec).
//!
//! Dispatch is single-threaded — the producer is `!Send` by design
//! (model A), so callers must invoke these from the producer's
//! construction thread.

use crate::{
    KeyEventKind, KeyboardInput, MouseEventKind, MouseInput, PointerDevice, PointerEventKind,
    PointerInput, WebSurfaceError,
};
use wpe_platform::{Event, EventType, InputSource, Modifiers, ViewExt};

// ============================================================================
// Pure-Rust translation helpers (unit-testable; no FFI dependency).
// ============================================================================

/// Map a scrying mouse-button-kind into a 1-based WebKit button index
/// (Left=1, Middle=2, Right=3 — matching the W3C `MouseEvent.button`
/// convention WebKit consumes). Returns `None` for non-button kinds
/// (Move / Wheel / etc).
pub(super) fn mouse_button_index(kind: MouseEventKind) -> Option<u32> {
    match kind {
        MouseEventKind::LeftButtonDown
        | MouseEventKind::LeftButtonUp
        | MouseEventKind::LeftButtonDoubleClick => Some(1),
        MouseEventKind::MiddleButtonDown
        | MouseEventKind::MiddleButtonUp
        | MouseEventKind::MiddleButtonDoubleClick => Some(2),
        MouseEventKind::RightButtonDown
        | MouseEventKind::RightButtonUp
        | MouseEventKind::RightButtonDoubleClick => Some(3),
        _ => None,
    }
}

/// Is this mouse kind a button-down event (single or double-click)?
pub(super) fn is_mouse_down(kind: MouseEventKind) -> bool {
    matches!(
        kind,
        MouseEventKind::LeftButtonDown
            | MouseEventKind::MiddleButtonDown
            | MouseEventKind::RightButtonDown
            | MouseEventKind::LeftButtonDoubleClick
            | MouseEventKind::MiddleButtonDoubleClick
            | MouseEventKind::RightButtonDoubleClick
    )
}

/// `press_count` for `wpe_event_pointer_button_new`: 2 for double-clicks,
/// 1 for single-click presses, 0 for any non-press kind (releases, Move,
/// Wheel — though Move/Wheel paths use different constructors, so 0 only
/// ever reaches the button constructor on releases in practice).
pub(super) fn mouse_press_count(kind: MouseEventKind) -> u32 {
    match kind {
        MouseEventKind::LeftButtonDoubleClick
        | MouseEventKind::MiddleButtonDoubleClick
        | MouseEventKind::RightButtonDoubleClick => 2,
        MouseEventKind::LeftButtonDown
        | MouseEventKind::MiddleButtonDown
        | MouseEventKind::RightButtonDown => 1,
        _ => 0,
    }
}

/// For `MouseEventKind::Wheel` / `HorizontalWheel`: return `(dx, dy)`
/// from scrying's `mouse_data` field (signed). Returns `(0.0, 0.0)`
/// for non-wheel kinds.
pub(super) fn wheel_deltas(ev: &MouseInput) -> (f64, f64) {
    match ev.kind {
        MouseEventKind::Wheel => (0.0, ev.mouse_data as f64),
        MouseEventKind::HorizontalWheel => (ev.mouse_data as f64, 0.0),
        _ => (0.0, 0.0),
    }
}

/// Translate scrying's pointer event into a WPEEventType + a "is move"
/// flag. Returns `None` for pointer kinds we don't dispatch
/// (Enter/Leave/CaptureChanged — those aren't input dispatch in WPE's
/// model: WPE emits enter/leave; hosts don't send them).
pub(super) fn pointer_kind_to_wpe(kind: PointerEventKind) -> Option<(EventType, bool)> {
    // (wpe-type, is_move)
    match kind {
        PointerEventKind::Update => Some((EventType::PointerMove, true)),
        // MVP: WPE has no `Activate` concept; treat the same as `Down`.
        PointerEventKind::Down | PointerEventKind::Activate => {
            Some((EventType::PointerDown, false))
        },
        PointerEventKind::Up => Some((EventType::PointerUp, false)),
        _ => None,
    }
}

/// Touch-side counterpart to `pointer_kind_to_wpe`. The WPE touch
/// event type set has `DOWN/UP/MOVE/CANCEL` rather than the pointer
/// set's `DOWN/UP/MOVE/ENTER/LEAVE`. Map `Leave` → `TOUCH_CANCEL`
/// (the closest analogue: the touch sequence is being abandoned).
pub(super) fn touch_kind_to_wpe(kind: PointerEventKind) -> Option<EventType> {
    match kind {
        PointerEventKind::Update => Some(EventType::TouchMove),
        PointerEventKind::Down | PointerEventKind::Activate => Some(EventType::TouchDown),
        PointerEventKind::Up => Some(EventType::TouchUp),
        PointerEventKind::Leave | PointerEventKind::CaptureChanged => Some(EventType::TouchCancel),
        // PointerEventKind::Enter has no touch analogue.
        _ => None,
    }
}

// ============================================================================
// Dispatch entry points — called from the WpeProducer trait impl.
// ============================================================================

/// Build the WPE modifier mask from scrying's `KeyModifierFlags`.
fn modifier_flags(m: crate::KeyModifierFlags) -> Modifiers {
    let mut bits = Modifiers::empty();
    bits.set(Modifiers::KEYBOARD_CONTROL, m.control);
    bits.set(Modifiers::KEYBOARD_SHIFT, m.shift);
    bits.set(Modifiers::KEYBOARD_ALT, m.alt);
    bits.set(Modifiers::KEYBOARD_META, m.meta);
    bits.set(Modifiers::KEYBOARD_CAPS_LOCK, m.caps_lock);
    bits
}

pub(super) fn dispatch_keyboard(view: &wpe_platform::View, ev: &KeyboardInput) {
    let ty = match ev.kind {
        KeyEventKind::Down => EventType::KeyboardKeyDown,
        KeyEventKind::Up => EventType::KeyboardKeyUp,
        // ModifiersChanged is a state notification; WPE has no direct
        // "modifiers-only" event. Skip the dispatch (the next real key
        // event carries the updated modifier mask anyway).
        KeyEventKind::ModifiersChanged => return,
    };
    // keyval = 0: WebKit derives it from the keycode internally.
    let event = Event::keyboard_new(
        ty,
        view,
        InputSource::Keyboard,
        0,
        modifier_flags(ev.modifiers),
        ev.virtual_key_code,
        0,
    );
    view.event(&event);
}

pub(super) fn dispatch_mouse(view: &wpe_platform::View, ev: &MouseInput) {
    let (x, y) = (ev.point.0 as f64, ev.point.1 as f64);
    let none = Modifiers::empty();
    let event = match ev.kind {
        MouseEventKind::Wheel | MouseEventKind::HorizontalWheel => {
            let (dx, dy) = wheel_deltas(ev);
            Event::scroll_new(
                view,
                InputSource::Mouse,
                0,
                none,
                dx,
                dy,
                false,
                false,
                x,
                y,
            )
        },
        MouseEventKind::Move => Event::pointer_move_new(
            EventType::PointerMove,
            view,
            InputSource::Mouse,
            0,
            none,
            x,
            y,
            0.0,
            0.0,
        ),
        kind => {
            // X-buttons and other kinds: silently no-op.
            let Some(button) = mouse_button_index(kind) else {
                return;
            };
            let ty = if is_mouse_down(kind) {
                EventType::PointerDown
            } else {
                EventType::PointerUp
            };
            Event::pointer_button_new(
                ty,
                view,
                InputSource::Mouse,
                0,
                none,
                button,
                x,
                y,
                mouse_press_count(kind),
            )
        },
    };
    view.event(&event);
}

/// Touch dispatches a touch event (sequence_id = `PointerInput.pointer_id`);
/// mouse and pen dispatch pointer button/move events.
///
/// **Headless-display caveat:** on WPE 2.52.3 headless, the touch
/// path through `wpe_view_event` blocks indefinitely (the headless
/// display doesn't provide the gesture-controller / screen state
/// WPE's touch dispatch needs to complete synchronously). The
/// translation is unit-tested; the runtime touch end-to-end belongs
/// in a non-headless target or behind a producer-provided
/// `WPEGestureController` (via `wpe_view_set_gesture_controller`).
/// Mouse/pen are unaffected.
pub(super) fn dispatch_pointer(
    view: &wpe_platform::View,
    ev: &PointerInput,
) -> Result<(), WebSurfaceError> {
    let (x, y) = (ev.point.0 as f64, ev.point.1 as f64);
    let none = Modifiers::empty();

    if ev.device == PointerDevice::Touch {
        let Some(ty) = touch_kind_to_wpe(ev.kind) else {
            return Ok(()); // Enter (no touch analogue) — silent no-op.
        };
        // sequence_id distinguishes simultaneous touches.
        let event = Event::touch_new(
            ty,
            view,
            InputSource::Touchscreen,
            0,
            none,
            ev.pointer_id,
            x,
            y,
        );
        view.event(&event);
        return Ok(());
    }

    let Some((ty, is_move)) = pointer_kind_to_wpe(ev.kind) else {
        return Ok(()); // Enter/Leave/CaptureChanged silently no-op
    };
    let source = match ev.device {
        PointerDevice::Pen => InputSource::Pen,
        // Touch handled above; Mouse is the remaining case.
        _ => InputSource::Mouse,
    };
    let event = if is_move {
        Event::pointer_move_new(ty, view, source, 0, none, x, y, 0.0, 0.0)
    } else {
        // Button 1 (left) for Activate/Down/Up; press count 1 for a press.
        let press_count = u32::from(ty == EventType::PointerDown);
        Event::pointer_button_new(ty, view, source, 0, none, 1, x, y, press_count)
    };
    view.event(&event);
    Ok(())
}

// ============================================================================
// Pure-Rust unit tests for the translation helpers (no display needed).
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_button_index_left_middle_right() {
        assert_eq!(mouse_button_index(MouseEventKind::LeftButtonDown), Some(1));
        assert_eq!(
            mouse_button_index(MouseEventKind::MiddleButtonDown),
            Some(2)
        );
        assert_eq!(mouse_button_index(MouseEventKind::RightButtonDown), Some(3));
    }

    #[test]
    fn mouse_button_index_double_clicks_match_single() {
        assert_eq!(
            mouse_button_index(MouseEventKind::LeftButtonDoubleClick),
            Some(1)
        );
    }

    #[test]
    fn mouse_button_index_non_button_kinds_return_none() {
        assert_eq!(mouse_button_index(MouseEventKind::Move), None);
        assert_eq!(mouse_button_index(MouseEventKind::Wheel), None);
        assert_eq!(mouse_button_index(MouseEventKind::XButtonDown), None);
    }

    #[test]
    fn is_mouse_down_classifies_correctly() {
        assert!(is_mouse_down(MouseEventKind::LeftButtonDown));
        assert!(is_mouse_down(MouseEventKind::MiddleButtonDoubleClick));
        assert!(!is_mouse_down(MouseEventKind::LeftButtonUp));
        assert!(!is_mouse_down(MouseEventKind::Move));
    }

    #[test]
    fn press_count_double_is_two_single_is_one_release_is_zero() {
        assert_eq!(mouse_press_count(MouseEventKind::LeftButtonDoubleClick), 2);
        assert_eq!(mouse_press_count(MouseEventKind::LeftButtonDown), 1);
        assert_eq!(mouse_press_count(MouseEventKind::LeftButtonUp), 0);
        assert_eq!(mouse_press_count(MouseEventKind::Move), 0);
    }

    #[test]
    fn wheel_deltas_vertical_and_horizontal() {
        let v = MouseInput {
            kind: MouseEventKind::Wheel,
            virtual_keys: Default::default(),
            mouse_data: 120,
            point: (0, 0),
        };
        assert_eq!(wheel_deltas(&v), (0.0, 120.0));
        let h = MouseInput {
            kind: MouseEventKind::HorizontalWheel,
            virtual_keys: Default::default(),
            mouse_data: -40,
            point: (0, 0),
        };
        assert_eq!(wheel_deltas(&h), (-40.0, 0.0));
        let m = MouseInput {
            kind: MouseEventKind::Move,
            virtual_keys: Default::default(),
            mouse_data: 999,
            point: (0, 0),
        };
        assert_eq!(wheel_deltas(&m), (0.0, 0.0));
    }

    #[test]
    fn pointer_kind_translation() {
        assert_eq!(
            pointer_kind_to_wpe(PointerEventKind::Update),
            Some((EventType::PointerMove, true))
        );
        assert_eq!(
            pointer_kind_to_wpe(PointerEventKind::Down),
            Some((EventType::PointerDown, false))
        );
        assert_eq!(
            pointer_kind_to_wpe(PointerEventKind::Up),
            Some((EventType::PointerUp, false))
        );
        assert_eq!(pointer_kind_to_wpe(PointerEventKind::Enter), None);
        assert_eq!(pointer_kind_to_wpe(PointerEventKind::Leave), None);
        assert_eq!(pointer_kind_to_wpe(PointerEventKind::CaptureChanged), None);
    }

    #[test]
    fn touch_kind_translation() {
        // Down/Up/Move map straightforwardly.
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::Down),
            Some(EventType::TouchDown)
        );
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::Activate),
            Some(EventType::TouchDown)
        );
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::Up),
            Some(EventType::TouchUp)
        );
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::Update),
            Some(EventType::TouchMove)
        );
        // Leave + CaptureChanged → TOUCH_CANCEL (the closest semantic
        // match: the touch sequence is being abandoned).
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::Leave),
            Some(EventType::TouchCancel)
        );
        assert_eq!(
            touch_kind_to_wpe(PointerEventKind::CaptureChanged),
            Some(EventType::TouchCancel)
        );
        // Enter has no touch analogue (touches don't "enter" a region
        // without a sequence start).
        assert_eq!(touch_kind_to_wpe(PointerEventKind::Enter), None);
    }
}
