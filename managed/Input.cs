// Shared by the runtime bridge and the generated editor project.
namespace RustCS.Ecs
{
    using System;
    using System.Buffers.Binary;
    using System.Numerics;

    // Wire order is independent of Bevy discriminants. See bevy/src/input.rs.
    public enum KeyCode
    {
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
        F28, F29, F30, F31, F32, F33, F34, F35
    }

    public enum MouseButton { Left, Right, Middle, Back, Forward }
    public enum MouseScrollUnit { Line, Pixel }
    public enum GamepadButton
    {
        South, East, North, West, C, Z, LeftTrigger, LeftTrigger2, RightTrigger, RightTrigger2, Select,
        Start, Mode, LeftThumb, RightThumb, DPadUp, DPadDown, DPadLeft, DPadRight
    }
    public enum GamepadAxis { LeftStickX, LeftStickY, LeftZ, RightStickX, RightStickY, RightZ }

    /// One immutable snapshot shared by every system in the frame.
    public sealed class Input
    {
        private const int KeyCount = (int)KeyCode.F35 + 1;
        private const int MouseCount = (int)MouseButton.Forward + 1;
        private const int Cursor = 1 + KeyCount + MouseCount;
        private const int Header = Cursor + 1 + 6 * sizeof(float) + 1 + sizeof(int);
        private readonly byte[] data;
        private readonly Gamepad[] pads;

        internal bool Matches(ReadOnlySpan<byte> bytes) => bytes.SequenceEqual(data);

        internal Input(ReadOnlySpan<byte> bytes)
        {
            if (bytes.Length < Header || bytes[0] != 1)
                throw new ArgumentException("Invalid input snapshot header.");
            int count = BinaryPrimitives.ReadInt32LittleEndian(bytes[(Header - 4)..]);
            if (count < 0 || (long)count * Gamepad.Size != bytes.Length - Header)
                throw new ArgumentException("Invalid input snapshot length.");
            if (bytes[Cursor] > 1 || bytes[Header - 5] > 1)
                throw new ArgumentException("Invalid cursor or scroll flags.");
            CheckButtons(bytes.Slice(1, KeyCount + MouseCount));

            // Rust reuses its buffer after dispatch. Keep only managed data.
            data = bytes.ToArray();
            pads = count == 0 ? Array.Empty<Gamepad>() : new Gamepad[count];
            for (int i = 0; i < count; i++)
                pads[i] = new Gamepad(data.AsMemory(Header + i * Gamepad.Size, Gamepad.Size));
        }

        internal static void CheckButtons(ReadOnlySpan<byte> flags)
        {
            foreach (byte flag in flags)
                if (flag > 7) throw new ArgumentException("Invalid input button flags.");
        }

        private byte Flags(KeyCode key) => data.AsSpan(1, KeyCount)[(int)key];
        private byte Flags(MouseButton button) => data.AsSpan(1 + KeyCount, MouseCount)[(int)button];
        public bool Pressed(KeyCode key) => (Flags(key) & 1) != 0;
        public bool JustPressed(KeyCode key) => (Flags(key) & 2) != 0;
        public bool JustReleased(KeyCode key) => (Flags(key) & 4) != 0;
        public bool Pressed(MouseButton button) => (Flags(button) & 1) != 0;
        public bool JustPressed(MouseButton button) => (Flags(button) & 2) != 0;
        public bool JustReleased(MouseButton button) => (Flags(button) & 4) != 0;

        private Vector2 Vector(int offset) => new(
            BinaryPrimitives.ReadSingleLittleEndian(data.AsSpan(offset)),
            BinaryPrimitives.ReadSingleLittleEndian(data.AsSpan(offset + 4)));

        /// Logical pixels from the top left of the primary window, or null outside.
        public Vector2? CursorPosition => data[Cursor] == 0 ? null : Vector(Cursor + 1);
        public Vector2 MouseDelta => Vector(Cursor + 9);
        public Vector2 ScrollDelta => Vector(Cursor + 17);
        public MouseScrollUnit ScrollUnit => (MouseScrollUnit)data[Header - 5];
        public ReadOnlySpan<Gamepad> Gamepads => pads;
    }

    public readonly struct Gamepad
    {
        private const int Buttons = (int)GamepadButton.DPadRight + 1;
        private const int Axes = (int)GamepadAxis.RightZ + 1;
        internal const int Size = sizeof(ulong) + Buttons + (Buttons + Axes) * sizeof(float);
        private readonly ReadOnlyMemory<byte> data;

        internal Gamepad(ReadOnlyMemory<byte> data)
        {
            Input.CheckButtons(data.Span.Slice(8, Buttons));
            this.data = data;
        }

        /// Generation-aware Bevy entity ID, valid within this world.
        public ulong Id => BinaryPrimitives.ReadUInt64LittleEndian(data.Span);
        private byte Flags(GamepadButton button) => data.Span.Slice(8, Buttons)[(int)button];
        public bool Pressed(GamepadButton button) => (Flags(button) & 1) != 0;
        public bool JustPressed(GamepadButton button) => (Flags(button) & 2) != 0;
        public bool JustReleased(GamepadButton button) => (Flags(button) & 4) != 0;

        public float Value(GamepadButton button)
        {
            if ((uint)button >= Buttons) throw new ArgumentOutOfRangeException(nameof(button));
            return BinaryPrimitives.ReadSingleLittleEndian(data.Span[(8 + Buttons + 4 * (int)button)..]);
        }

        public float Axis(GamepadAxis axis)
        {
            if ((uint)axis >= Axes) throw new ArgumentOutOfRangeException(nameof(axis));
            return BinaryPrimitives.ReadSingleLittleEndian(data.Span[(8 + 5 * Buttons + 4 * (int)axis)..]);
        }

        public Vector2 LeftStick => new(Axis(GamepadAxis.LeftStickX), Axis(GamepadAxis.LeftStickY));
        public Vector2 RightStick => new(Axis(GamepadAxis.RightStickX), Axis(GamepadAxis.RightStickY));
    }
}
