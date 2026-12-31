//! One Bevy input snapshot per frame, only for scripts requesting Input.
use bevy_ecs::prelude::*;
use bevy_input::{
    ButtonInput,
    gamepad::{Gamepad, GamepadAxis, GamepadButton},
    keyboard::KeyCode,
    mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton, MouseScrollUnit},
};
use bevy_window::{PrimaryWindow, Window};
use std::hash::Hash;

// Explicit wire order. Never transmute platform-specific enum discriminants.
#[rustfmt::skip]
const KEYS: &[KeyCode] = {
    use KeyCode::*;
    &[
        Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2, Digit3,
        Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash, IntlRo, IntlYen, KeyA,
        KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP,
        KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ, Minus, Period, Quote, Semicolon,
        Slash, AltLeft, AltRight, Backspace, CapsLock, ContextMenu, ControlLeft, ControlRight,
        Enter, SuperLeft, SuperRight, ShiftLeft, ShiftRight, Space, Tab, Convert, KanaMode, Lang1,
        Lang2, Lang3, Lang4, Lang5, NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp,
        ArrowDown, ArrowLeft, ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3,
        Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace,
        NumpadClear, NumpadClearEntry, NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter,
        NumpadEqual, NumpadHash, NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall,
        NumpadMemoryStore, NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft, NumpadParenRight,
        NumpadStar, NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock, Pause, BrowserBack,
        BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
        Eject, LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause, MediaSelect, MediaStop,
        MediaTrackNext, MediaTrackPrevious, Power, Sleep, AudioVolumeDown, AudioVolumeMute,
        AudioVolumeUp, WakeUp, Meta, Hyper, Turbo, Abort, Resume, Suspend, Again, Copy, Cut, Find,
        Open, Paste, Props, Select, Undo, Hiragana, Katakana, F1, F2, F3, F4, F5, F6, F7, F8, F9,
        F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24, F25, F26, F27,
        F28, F29, F30, F31, F32, F33, F34, F35,
    ]
};
const MOUSE: &[MouseButton] = {
    use MouseButton::*;
    &[Left, Right, Middle, Back, Forward]
};

pub(super) struct InputSampler {
    window: QueryState<&'static Window, With<PrimaryWindow>>,
    pads: QueryState<Entity, With<Gamepad>>,
    connected: Vec<Entity>,
    bytes: Vec<u8>,
}

impl InputSampler {
    pub fn new(world: &mut World) -> Self {
        // In headless hosts these are also convenient injection points.
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<AccumulatedMouseMotion>();
        world.init_resource::<AccumulatedMouseScroll>();
        Self {
            window: world.query_filtered(),
            pads: world.query_filtered(),
            connected: Vec::new(),
            bytes: Vec::new(),
        }
    }

    pub fn capture(&mut self, world: &World) -> &[u8] {
        let data = &mut self.bytes;
        data.clear();
        data.push(1); // input protocol version
        buttons(data, world.get_resource(), KEYS);
        buttons(data, world.get_resource(), MOUSE);

        let cursor = self
            .window
            .single(world)
            .ok()
            .and_then(Window::cursor_position);
        let motion = world
            .get_resource::<AccumulatedMouseMotion>()
            .copied()
            .unwrap_or_default();
        let scroll = world
            .get_resource::<AccumulatedMouseScroll>()
            .copied()
            .unwrap_or_default();
        data.push(u8::from(cursor.is_some()));
        for v in [cursor.unwrap_or_default(), motion.delta, scroll.delta] {
            data.extend(v.x.to_le_bytes());
            data.extend(v.y.to_le_bytes());
        }
        data.push(match scroll.unit {
            MouseScrollUnit::Line => 0,
            MouseScrollUnit::Pixel => 1,
        });

        self.connected.clear();
        self.connected.extend(self.pads.iter(world));
        self.connected.sort_unstable_by_key(|e| e.to_bits());
        data.extend((self.connected.len() as u32).to_le_bytes());
        for &entity in &self.connected {
            let pad = world.get::<Gamepad>(entity).unwrap();
            data.extend(entity.to_bits().to_le_bytes());
            buttons(data, Some(pad.digital()), &GamepadButton::all());
            for button in GamepadButton::all() {
                data.extend(pad.get(button).unwrap_or_default().to_le_bytes());
            }
            for axis in GamepadAxis::all() {
                data.extend(pad.get(axis).unwrap_or_default().to_le_bytes());
            }
        }
        data
    }
}

// Preserve Bevy's independent transitions, including press and release in
// the same frame. Only scan the mapping for active buttons.
fn buttons<T: Copy + Eq + Hash + Send + Sync + 'static>(
    data: &mut Vec<u8>,
    input: Option<&ButtonInput<T>>,
    mapping: &[T],
) {
    let start = data.len();
    data.resize(start + mapping.len(), 0);
    let Some(input) = input else { return };
    let mut mark = |button: &T, flag| {
        if let Some(index) = mapping.iter().position(|b| b == button) {
            data[start + index] |= flag;
        }
    };
    for key in input.get_pressed() {
        mark(key, 1);
    }
    for key in input.get_just_pressed() {
        mark(key, 2);
    }
    for key in input.get_just_released() {
        mark(key, 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_wire_order_matches_managed_enums() {
        fn check<T: std::fmt::Debug>(name: &str, mapping: &[T]) {
            let source = include_str!("../../managed/Input.cs");
            let body = source.split_once(&format!("public enum {name}")).unwrap().1;
            let fields = body.split_once('{').unwrap().1.split_once('}').unwrap().0;
            let managed: Vec<_> = fields.split(',').map(str::trim).collect();
            let native: Vec<_> = mapping.iter().map(|v| format!("{v:?}")).collect();
            assert_eq!(native, managed, "{name} wire IDs");
        }
        check("KeyCode", KEYS);
        check("MouseButton", MOUSE);
        check("GamepadButton", &GamepadButton::all());
        check("GamepadAxis", &GamepadAxis::all());
    }
}
