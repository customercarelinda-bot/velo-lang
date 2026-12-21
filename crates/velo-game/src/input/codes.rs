//! Stable Velo input numbers. Never export the platform's scan codes or enum ordinals.

#[cfg(not(target_arch = "wasm32"))]
use gilrs::Button;
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
use winit::{event::MouseButton, keyboard::KeyCode};

// Native conversion and the public names consumed by the language share one table.
macro_rules! mapping {
    ($platform:meta, $table:ident, $convert:ident, $ty:ident, $($name:ident = $id:literal $(=> $physical:ident)?),+ $(,)?) => {
        pub const $table: &[(&str, i64)] = &[$((stringify!($name), $id)),+];

        #[cfg($platform)]
        pub(super) fn $convert(key: $ty) -> Option<i64> {
            match key {
                $($($ty::$physical => Some($id),)?)+
                _ => None,
            }
        }
    };
}

#[rustfmt::skip]
mapping!(any(not(target_arch = "wasm32"), target_os = "unknown"), KEYS, keyboard, KeyCode,
    Backspace = 8 => Backspace, Tab = 9 => Tab, Enter = 13 => Enter,
    Escape = 27 => Escape, Space = 32 => Space,
    Quote = 39 => Quote, Comma = 44 => Comma, Minus = 45 => Minus,
    Period = 46 => Period, Slash = 47 => Slash,
    Digit0 = 48 => Digit0, Digit1 = 49 => Digit1, Digit2 = 50 => Digit2,
    Digit3 = 51 => Digit3, Digit4 = 52 => Digit4, Digit5 = 53 => Digit5,
    Digit6 = 54 => Digit6, Digit7 = 55 => Digit7, Digit8 = 56 => Digit8, Digit9 = 57 => Digit9,
    Semicolon = 59 => Semicolon, Equal = 61 => Equal,
    A = 65 => KeyA, B = 66 => KeyB, C = 67 => KeyC, D = 68 => KeyD,
    E = 69 => KeyE, F = 70 => KeyF, G = 71 => KeyG, H = 72 => KeyH,
    I = 73 => KeyI, J = 74 => KeyJ, K = 75 => KeyK, L = 76 => KeyL,
    M = 77 => KeyM, N = 78 => KeyN, O = 79 => KeyO, P = 80 => KeyP,
    Q = 81 => KeyQ, R = 82 => KeyR, S = 83 => KeyS, T = 84 => KeyT,
    U = 85 => KeyU, V = 86 => KeyV, W = 87 => KeyW, X = 88 => KeyX,
    Y = 89 => KeyY, Z = 90 => KeyZ,
    BracketLeft = 91 => BracketLeft, Backslash = 92 => Backslash,
    BracketRight = 93 => BracketRight, Backquote = 96 => Backquote,
    Delete = 127 => Delete,
    Left = 256 => ArrowLeft, Right = 257 => ArrowRight,
    Up = 258 => ArrowUp, Down = 259 => ArrowDown,
    Shift = 260, Control = 261, Alt = 262, Super = 263,
    ShiftLeft = 264 => ShiftLeft, ShiftRight = 265 => ShiftRight,
    ControlLeft = 266 => ControlLeft, ControlRight = 267 => ControlRight,
    AltLeft = 268 => AltLeft, AltRight = 269 => AltRight,
    SuperLeft = 270 => SuperLeft, SuperRight = 271 => SuperRight,
    Insert = 272 => Insert, Home = 273 => Home, End = 274 => End,
    PageUp = 275 => PageUp, PageDown = 276 => PageDown,
    CapsLock = 277 => CapsLock, ScrollLock = 278 => ScrollLock,
    NumLock = 279 => NumLock, Pause = 280 => Pause, PrintScreen = 281 => PrintScreen,
    ContextMenu = 282 => ContextMenu,
    F1 = 301 => F1, F2 = 302 => F2, F3 = 303 => F3, F4 = 304 => F4,
    F5 = 305 => F5, F6 = 306 => F6, F7 = 307 => F7, F8 = 308 => F8,
    F9 = 309 => F9, F10 = 310 => F10, F11 = 311 => F11, F12 = 312 => F12,
    F13 = 313 => F13, F14 = 314 => F14, F15 = 315 => F15, F16 = 316 => F16,
    F17 = 317 => F17, F18 = 318 => F18, F19 = 319 => F19, F20 = 320 => F20,
    F21 = 321 => F21, F22 = 322 => F22, F23 = 323 => F23, F24 = 324 => F24,
    Numpad0 = 340 => Numpad0, Numpad1 = 341 => Numpad1, Numpad2 = 342 => Numpad2,
    Numpad3 = 343 => Numpad3, Numpad4 = 344 => Numpad4, Numpad5 = 345 => Numpad5,
    Numpad6 = 346 => Numpad6, Numpad7 = 347 => Numpad7, Numpad8 = 348 => Numpad8,
    Numpad9 = 349 => Numpad9, NumpadAdd = 350 => NumpadAdd,
    NumpadSubtract = 351 => NumpadSubtract, NumpadMultiply = 352 => NumpadMultiply,
    NumpadDivide = 353 => NumpadDivide, NumpadDecimal = 354 => NumpadDecimal,
    NumpadEnter = 355 => NumpadEnter, NumpadEqual = 356 => NumpadEqual,
);

mapping!(any(not(target_arch = "wasm32"), target_os = "unknown"), MOUSE, mouse, MouseButton,
    Left = 500 => Left, Right = 501 => Right, Middle = 502 => Middle,
    Back = 503 => Back, Forward = 504 => Forward,
);

mapping!(not(target_arch = "wasm32"), PAD, gamepad, Button,
    South = 1000 => South, East = 1001 => East, West = 1002 => West, North = 1003 => North,
    LeftTrigger = 1004 => LeftTrigger, RightTrigger = 1005 => RightTrigger,
    LeftTrigger2 = 1006 => LeftTrigger2, RightTrigger2 = 1007 => RightTrigger2,
    Select = 1008 => Select, Start = 1009 => Start, Mode = 1010 => Mode,
    LeftThumb = 1011 => LeftThumb, RightThumb = 1012 => RightThumb,
    DPadUp = 1013 => DPadUp, DPadDown = 1014 => DPadDown,
    DPadLeft = 1015 => DPadLeft, DPadRight = 1016 => DPadRight,
    C = 1017 => C, Z = 1018 => Z,
);

macro_rules! events {
    ($($key:ident $name:ident = $kind:literal),+ $(,)?) => {
        pub const EVENTS: &[(&str, i64)] = &[$((stringify!($name), $kind)),+];
        $(pub(super) const $key: i64 = $kind;)+
    };
}

events!(
    KEY_PRESSED KeyPressed = 1, KEY_RELEASED KeyReleased = 2,
    MOUSE_PRESSED MousePressed = 3, MOUSE_RELEASED MouseReleased = 4,
    MOUSE_MOVED MouseMoved = 5, MOUSE_WHEEL MouseWheel = 6,
    PAD_CONNECTED PadConnected = 7, PAD_DISCONNECTED PadDisconnected = 8,
    PAD_PRESSED PadPressed = 9, PAD_RELEASED PadReleased = 10, PAD_AXIS PadAxis = 11,
    FOCUSED Focused = 12, RESIZED Resized = 13, CLOSE Close = 14, MOUSE_MOTION MouseMotion = 15,
);
