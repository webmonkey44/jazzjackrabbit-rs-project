//! `Input::ControlScheme`: the players' mappings (keyboard keys as nCine `Keys`, gamepad buttons and axes packed
//! as `MappingTarget::Data`, kept in the config), their defaults, and the actions they give for the game
//! (`FetchProcessedInput()`, without the analog movement vector) and for the menus (`FetchNavigation()`).
//! The pressed keys and the gamepads' states are fed by the window's event loop ([`with_input`]).

use std::cell::RefCell;

pub const MAX_PLAYERS: usize = 4;
/// `PlayerAction::Count`
pub const ACTION_COUNT: usize = 21;
/// `PlayerAction::CountInMenu`
pub const COUNT_IN_MENU: usize = 11;
/// `RemapControlsSection::MaxTargetCount`
pub const MAX_TARGET_COUNT: usize = 6;

pub const GAMEPAD_MASK: u32 = 0x8000_0000;
pub const GAMEPAD_ANALOG_MASK: u32 = 0x4000_0000;
pub const GAMEPAD_NEGATIVE_MASK: u32 = 0x2000_0000;
pub const GAMEPAD_INDEX_MASK: u32 = 0x0FFF_0000;
pub const BUTTON_MASK: u32 = 0x0000_FFFF;

/// `IInputManager` dead zones
const ANALOG_IN_BUTTON_DEAD_ZONE: f32 = 0.85;
const ANALOG_OUT_BUTTON_DEAD_ZONE: f32 = 0.4;
const TRIGGER_BUTTON_DEAD_ZONE: f32 = 0.02;
/// `ControlScheme::GamepadDeadZone`
const GAMEPAD_DEAD_ZONE: f32 = 0.1;

/// `PlayerAction`
pub mod pa {
    pub const LEFT: usize = 0;
    pub const RIGHT: usize = 1;
    pub const UP: usize = 2;
    pub const DOWN: usize = 3;
    pub const BUTTSTOMP: usize = 4;
    pub const FIRE: usize = 5;
    pub const JUMP: usize = 6;
    pub const RUN: usize = 7;
    pub const CHANGE_WEAPON: usize = 8;
    pub const MENU: usize = 9;
    pub const CONSOLE: usize = 10;
    pub const SWITCH_TO_BLASTER: usize = 11;
}

/// `ButtonName` (the same numbering as SDL's game controller buttons)
pub mod button {
    pub const A: u32 = 0;
    pub const B: u32 = 1;
    pub const X: u32 = 2;
    pub const Y: u32 = 3;
    pub const START: u32 = 6;
    pub const UP: u32 = 11;
    pub const DOWN: u32 = 12;
    pub const LEFT: u32 = 13;
    pub const RIGHT: u32 = 14;
    pub const COUNT: usize = 21;
}

/// `AxisName` (the same numbering as SDL's game controller axes)
pub mod axis {
    pub const LEFT_X: u32 = 0;
    pub const LEFT_Y: u32 = 1;
    pub const LEFT_TRIGGER: u32 = 4;
    pub const RIGHT_TRIGGER: u32 = 5;
    pub const COUNT: usize = 6;
}

/// nCine `Keys` (by value) -> SDL2 keycode (0: none); generated from Keys.h + SdlKeys.cpp + SDL_keycode.h
pub const KEY_TO_SDL: [i32; 228] = [
    0x8, // 0 Backspace
    0x9, // 1 Tab
    0xd, // 2 Return
    0x1b, // 3 Escape
    0x20, // 4 Space
    0x27, // 5 Quote
    0x2b, // 6 Plus
    0x2c, // 7 Comma
    0x2d, // 8 Minus
    0x2e, // 9 Period
    0x2f, // 10 Slash
    0x30, // 11 D0
    0x31, // 12 D1
    0x32, // 13 D2
    0x33, // 14 D3
    0x34, // 15 D4
    0x35, // 16 D5
    0x36, // 17 D6
    0x37, // 18 D7
    0x38, // 19 D8
    0x39, // 20 D9
    0x3b, // 21 Semicolon
    0x5b, // 22 LeftBracket
    0x5c, // 23 Backslash
    0x5d, // 24 RightBracket
    0x60, // 25 Backquote
    0x61, // 26 A
    0x62, // 27 B
    0x63, // 28 C
    0x64, // 29 D
    0x65, // 30 E
    0x66, // 31 F
    0x67, // 32 G
    0x68, // 33 H
    0x69, // 34 I
    0x6a, // 35 J
    0x6b, // 36 K
    0x6c, // 37 L
    0x6d, // 38 M
    0x6e, // 39 N
    0x6f, // 40 O
    0x70, // 41 P
    0x71, // 42 Q
    0x72, // 43 R
    0x73, // 44 S
    0x74, // 45 T
    0x75, // 46 U
    0x76, // 47 V
    0x77, // 48 W
    0x78, // 49 X
    0x79, // 50 Y
    0x7a, // 51 Z
    0x7f, // 52 Delete
    0x40000062, // 53 NumPad0
    0x40000059, // 54 NumPad1
    0x4000005a, // 55 NumPad2
    0x4000005b, // 56 NumPad3
    0x4000005c, // 57 NumPad4
    0x4000005d, // 58 NumPad5
    0x4000005e, // 59 NumPad6
    0x4000005f, // 60 NumPad7
    0x40000060, // 61 NumPad8
    0x40000061, // 62 NumPad9
    0x40000063, // 63 NumPadPeriod
    0x40000054, // 64 NumPadDivide
    0x40000055, // 65 NumPadMultiply
    0x40000056, // 66 NumPadMinus
    0x40000057, // 67 NumPadPlus
    0x40000058, // 68 NumPadEnter
    0x40000067, // 69 NumPadEquals
    0x40000052, // 70 Up
    0x40000051, // 71 Down
    0x4000004f, // 72 Right
    0x40000050, // 73 Left
    0x40000049, // 74 Insert
    0x4000004a, // 75 Home
    0x4000004d, // 76 End
    0x4000004b, // 77 PageUp
    0x4000004e, // 78 PageDown
    0x4000003a, // 79 F1
    0x4000003b, // 80 F2
    0x4000003c, // 81 F3
    0x4000003d, // 82 F4
    0x4000003e, // 83 F5
    0x4000003f, // 84 F6
    0x40000040, // 85 F7
    0x40000041, // 86 F8
    0x40000042, // 87 F9
    0x40000043, // 88 F10
    0x40000044, // 89 F11
    0x40000045, // 90 F12
    0x40000068, // 91 F13
    0x40000069, // 92 F14
    0x4000006a, // 93 F15
    0x40000053, // 94 NumLock
    0x40000039, // 95 CapsLock
    0x40000047, // 96 ScrollLock
    0x400000e5, // 97 RShift
    0x400000e1, // 98 LShift
    0x400000e4, // 99 RCtrl
    0x400000e0, // 100 LCtrl
    0x400000e6, // 101 RAlt
    0x400000e2, // 102 LAlt
    0x400000e7, // 103 RSuper
    0x400000e3, // 104 LSuper
    0x40000046, // 105 PrintScreen
    0x40000048, // 106 Pause
    0x40000076, // 107 Menu
    0x4000009c, // 108 Clear
    0x21, // 109 Exclaim
    0x22, // 110 QuoteDbl
    0x23, // 111 Hash
    0x24, // 112 Dollar
    0x26, // 113 Ampersand
    0x28, // 114 LeftParen
    0x29, // 115 RightParen
    0x2a, // 116 Asterisk
    0x3a, // 117 Colon
    0x3c, // 118 Less
    0x3d, // 119 Equals
    0x3e, // 120 Greater
    0x3f, // 121 Question
    0x40, // 122 At
    0x5e, // 123 Caret
    0x5f, // 124 Underscore
    0x40000101, // 125 Mode
    0x40000065, // 126 Application
    0x40000075, // 127 Help
    0x4000009a, // 128 SysReq
    0x40000066, // 129 Power
    0x4000007a, // 130 Undo
    0x0, // 131 World1
    0x0, // 132 World2
    0x0, // 133 SoftLeft
    0x0, // 134 SoftRight
    0x0, // 135 Back
    0x0, // 136 Call
    0x0, // 137 EndCall
    0x0, // 138 Star
    0x0, // 139 Pound
    0x0, // 140 DpadCenter
    0x0, // 141 VolumeUp
    0x0, // 142 VolumeDown
    0x0, // 143 Camera
    0x0, // 144 Sym
    0x0, // 145 Explorer
    0x0, // 146 Envelope
    0x0, // 147 Num
    0x0, // 148 HeadsetHook
    0x0, // 149 Focus
    0x0, // 150 Notification
    0x0, // 151 Search
    0x0, // 152 MediaPlayPause
    0x0, // 153 MediaStop
    0x0, // 154 MediaNext
    0x0, // 155 MediaPrevious
    0x0, // 156 MediaRewind
    0x0, // 157 MediaFastForward
    0x0, // 158 Mute
    0x0, // 159 PictSymbols
    0x0, // 160 SwitchCharset
    0x0, // 161 ButtonA
    0x0, // 162 ButtonB
    0x0, // 163 ButtonC
    0x0, // 164 ButtonX
    0x0, // 165 ButtonY
    0x0, // 166 ButtonZ
    0x0, // 167 ButtonL1
    0x0, // 168 ButtonR1
    0x0, // 169 ButtonL2
    0x0, // 170 ButtonR2
    0x0, // 171 ButtonThumbLeft
    0x0, // 172 ButtonThumbRight
    0x0, // 173 ButtonStart
    0x0, // 174 ButtonSelect
    0x0, // 175 ButtonMode
    0x0, // 176 FunctionKey
    0x0, // 177 MoveHome
    0x0, // 178 MoveEnd
    0x0, // 179 Forward
    0x0, // 180 MediaPlay
    0x0, // 181 MediaPause
    0x0, // 182 MediaClose
    0x0, // 183 MediaEject
    0x0, // 184 MediaRecord
    0x0, // 185 NumPadComma
    0x0, // 186 NumPadLeftParen
    0x0, // 187 NumPadRightParen
    0x0, // 188 VolumeMute
    0x0, // 189 Info
    0x0, // 190 ChannelUp
    0x0, // 191 ChannelDown
    0x0, // 192 ZoomIn
    0x0, // 193 ZoomOut
    0x0, // 194 TV
    0x0, // 195 Window
    0x0, // 196 Guide
    0x0, // 197 DVR
    0x0, // 198 Bookmark
    0x0, // 199 Captions
    0x0, // 200 Settings
    0x0, // 201 TVPower
    0x0, // 202 TVInput
    0x0, // 203 STBPower
    0x0, // 204 STBInput
    0x0, // 205 AVRPower
    0x0, // 206 AVRInput
    0x0, // 207 ProgRed
    0x0, // 208 ProgGreen
    0x0, // 209 ProgYellow
    0x0, // 210 ProgBlue
    0x0, // 211 AppSwitch
    0x0, // 212 Button1
    0x0, // 213 Button2
    0x0, // 214 Button3
    0x0, // 215 Button4
    0x0, // 216 Button5
    0x0, // 217 Button6
    0x0, // 218 Button7
    0x0, // 219 Button8
    0x0, // 220 Button9
    0x0, // 221 Button10
    0x0, // 222 Button11
    0x0, // 223 Button12
    0x0, // 224 Button13
    0x0, // 225 Button14
    0x0, // 226 Button15
    0x0, // 227 Button16
];

/// nCine `Keys` names
#[allow(dead_code)]
pub const KEY_NAMES: [&str; 228] = [
    "Backspace", "Tab", "Return", "Escape", "Space", "Quote", "Plus", "Comma", "Minus", "Period", "Slash", "D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "Semicolon", "LeftBracket", "Backslash", "RightBracket", "Backquote", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "Delete", "NumPad0", "NumPad1", "NumPad2", "NumPad3", "NumPad4", "NumPad5", "NumPad6", "NumPad7", "NumPad8", "NumPad9", "NumPadPeriod", "NumPadDivide", "NumPadMultiply", "NumPadMinus", "NumPadPlus", "NumPadEnter", "NumPadEquals", "Up", "Down", "Right", "Left", "Insert", "Home", "End", "PageUp", "PageDown", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "NumLock", "CapsLock", "ScrollLock", "RShift", "LShift", "RCtrl", "LCtrl", "RAlt", "LAlt", "RSuper", "LSuper", "PrintScreen", "Pause", "Menu", "Clear", "Exclaim", "QuoteDbl", "Hash", "Dollar", "Ampersand", "LeftParen", "RightParen", "Asterisk", "Colon", "Less", "Equals", "Greater", "Question", "At", "Caret", "Underscore", "Mode", "Application", "Help", "SysReq", "Power", "Undo", "World1", "World2", "SoftLeft", "SoftRight", "Back", "Call", "EndCall", "Star", "Pound", "DpadCenter", "VolumeUp", "VolumeDown", "Camera", "Sym", "Explorer", "Envelope", "Num", "HeadsetHook", "Focus", "Notification", "Search", "MediaPlayPause", "MediaStop", "MediaNext", "MediaPrevious", "MediaRewind", "MediaFastForward", "Mute", "PictSymbols", "SwitchCharset", "ButtonA", "ButtonB", "ButtonC", "ButtonX", "ButtonY", "ButtonZ", "ButtonL1", "ButtonR1", "ButtonL2", "ButtonR2", "ButtonThumbLeft", "ButtonThumbRight", "ButtonStart", "ButtonSelect", "ButtonMode", "FunctionKey", "MoveHome", "MoveEnd", "Forward", "MediaPlay", "MediaPause", "MediaClose", "MediaEject", "MediaRecord", "NumPadComma", "NumPadLeftParen", "NumPadRightParen", "VolumeMute", "Info", "ChannelUp", "ChannelDown", "ZoomIn", "ZoomOut", "TV", "Window", "Guide", "DVR", "Bookmark", "Captions", "Settings", "TVPower", "TVInput", "STBPower", "STBInput", "AVRPower", "AVRInput", "ProgRed", "ProgGreen", "ProgYellow", "ProgBlue", "AppSwitch", "Button1", "Button2", "Button3", "Button4", "Button5", "Button6", "Button7", "Button8", "Button9", "Button10", "Button11", "Button12", "Button13", "Button14", "Button15", "Button16",
];
pub const K_BACKSPACE: u32 = 0;
pub const K_LEFT: u32 = 73;
pub const K_RIGHT: u32 = 72;
pub const K_UP: u32 = 70;
pub const K_DOWN: u32 = 71;
pub const K_SPACE: u32 = 4;
pub const K_V: u32 = 47;
pub const K_C: u32 = 28;
pub const K_X: u32 = 49;
pub const K_ESCAPE: u32 = 3;
pub const K_BACKQUOTE: u32 = 25;
pub const K_T: u32 = 45;
pub const K_D0: u32 = 11;
pub const K_D1: u32 = 12;
pub const K_D9: u32 = 20;
pub const K_RETURN: u32 = 2;
pub const K_NUM_PAD_ENTER: u32 = 68;
pub const K_DELETE: u32 = 52;
pub const K_HOME: u32 = 75;
pub const K_END: u32 = 76;
pub const K_A: u32 = 26;
pub const K_D: u32 = 29;
pub const K_W: u32 = 48;
pub const K_S: u32 = 44;
pub const K_R: u32 = 43;
pub const K_F: u32 = 31;
pub const K_G: u32 = 32;
pub const K_Q: u32 = 42;
pub const K_NUM_PAD4: u32 = 57;
pub const K_NUM_PAD6: u32 = 59;
pub const K_NUM_PAD8: u32 = 61;
pub const K_NUM_PAD5: u32 = 58;
pub const K_NUM_PAD_PLUS: u32 = 67;
pub const K_NUM_PAD_MINUS: u32 = 66;
pub const K_NUM_PAD7: u32 = 60;
pub const K_H: u32 = 33;
pub const K_K: u32 = 36;
pub const K_U: u32 = 46;
pub const K_J: u32 = 35;
pub const K_O: u32 = 40;
pub const K_L: u32 = 37;
pub const K_SEMICOLON: u32 = 21;
pub const K_Y: u32 = 50;

pub type Mappings = Vec<Vec<Vec<u32>>>;

/// `CreateTarget(gamepadIndex, button)`
pub fn button_target(pad: u32, b: u32) -> u32 {
    GAMEPAD_MASK | ((pad << 16) & GAMEPAD_INDEX_MASK) | b
}

/// `CreateTarget(gamepadIndex, axis, negative)`
pub fn axis_target(pad: u32, a: u32, negative: bool) -> u32 {
    GAMEPAD_MASK | GAMEPAD_ANALOG_MASK | ((pad << 16) & GAMEPAD_INDEX_MASK) | a | if negative { GAMEPAD_NEGATIVE_MASK } else { 0 }
}

/// `ControlScheme::Reset()`: the default mappings of all four players
pub fn defaults() -> Mappings {
    let mut m: Mappings = vec![vec![Vec::new(); ACTION_COUNT]; MAX_PLAYERS];
    {
        let f = &mut m[0];
        f[pa::LEFT] = vec![K_LEFT, button_target(0, button::LEFT), axis_target(0, axis::LEFT_X, true)];
        f[pa::RIGHT] = vec![K_RIGHT, button_target(0, button::RIGHT), axis_target(0, axis::LEFT_X, false)];
        f[pa::UP] = vec![K_UP, button_target(0, button::UP), axis_target(0, axis::LEFT_Y, true)];
        f[pa::DOWN] = vec![K_DOWN, button_target(0, button::DOWN), axis_target(0, axis::LEFT_Y, false)];
        f[pa::BUTTSTOMP] = vec![K_DOWN, button_target(0, button::DOWN), axis_target(0, axis::LEFT_Y, false)];
        f[pa::FIRE] = vec![K_SPACE, button_target(0, button::X), axis_target(0, axis::RIGHT_TRIGGER, false)];
        f[pa::JUMP] = vec![K_V, button_target(0, button::A)];
        f[pa::RUN] = vec![K_C, button_target(0, button::B), axis_target(0, axis::LEFT_TRIGGER, false)];
        f[pa::CHANGE_WEAPON] = vec![K_X, button_target(0, button::Y)];
        f[pa::MENU] = vec![K_ESCAPE, button_target(0, button::START)];
        f[pa::CONSOLE] = vec![K_BACKQUOTE, K_T];
        let digits = [K_D1, K_D1 + 1, K_D1 + 2, K_D1 + 3, K_D1 + 4, K_D1 + 5, K_D1 + 6, K_D1 + 7, K_D9, K_D0];
        for (i, k) in digits.iter().enumerate() {
            f[pa::SWITCH_TO_BLASTER + i] = vec![*k];
        }
    }
    let kb: [[u32; 6]; 3] = [
        [K_A, K_D, K_W, K_S, K_R, K_F],
        [K_NUM_PAD4, K_NUM_PAD6, K_NUM_PAD8, K_NUM_PAD5, K_NUM_PAD_ENTER, K_NUM_PAD_PLUS],
        [K_H, K_K, K_U, K_J, K_O, K_L],
    ];
    let kb2: [[u32; 2]; 3] = [[K_G, K_Q], [K_NUM_PAD_MINUS, K_NUM_PAD7], [K_SEMICOLON, K_Y]];
    for p in 1..MAX_PLAYERS {
        let (k, k2) = (kb[p - 1], kb2[p - 1]);
        let pad = p as u32;
        let c = &mut m[p];
        c[pa::LEFT] = vec![k[0], button_target(pad, button::LEFT), axis_target(pad, axis::LEFT_X, true)];
        c[pa::RIGHT] = vec![k[1], button_target(pad, button::RIGHT), axis_target(pad, axis::LEFT_X, false)];
        c[pa::UP] = vec![k[2], button_target(pad, button::UP), axis_target(pad, axis::LEFT_Y, true)];
        c[pa::DOWN] = vec![k[3], button_target(pad, button::DOWN), axis_target(pad, axis::LEFT_Y, false)];
        c[pa::BUTTSTOMP] = vec![k[3], button_target(pad, button::DOWN), axis_target(pad, axis::LEFT_Y, false)];
        c[pa::FIRE] = vec![k[4], button_target(pad, button::X), axis_target(pad, axis::RIGHT_TRIGGER, false)];
        c[pa::JUMP] = vec![k[5], button_target(pad, button::A)];
        c[pa::RUN] = vec![k2[0], button_target(pad, button::B), axis_target(pad, axis::LEFT_TRIGGER, false)];
        c[pa::CHANGE_WEAPON] = vec![k2[1], button_target(pad, button::Y)];
        c[pa::MENU] = vec![button_target(pad, button::START)];
    }
    m
}

/// The config's mappings over the defaults (`PreferencesCache::Initialize()`): the players and actions it has
/// replace the default ones, and the first player's Menu gets Escape back when it was left with nothing
pub fn from_config(read: &Mappings) -> Mappings {
    let mut m = defaults();
    for (i, pm) in read.iter().enumerate().take(MAX_PLAYERS) {
        for (j, t) in pm.iter().enumerate().take(ACTION_COUNT) {
            m[i][j] = t.clone();
        }
    }
    if m[0][pa::MENU].is_empty() {
        m[0][pa::MENU].push(K_ESCAPE);
    }
    m
}

/// A gamepad's state (`JoyMappedState`): axes in -1..1 (triggers 0..1)
#[derive(Clone, Copy, Default, PartialEq)]
pub struct PadState {
    pub buttons: [bool; button::COUNT],
    pub axes: [f32; axis::COUNT],
}

/// A gamepad's own device as the input diagnostics show it (`JoystickState`, the name and the GUID)
#[derive(Clone, Debug, Default)]
pub struct RawPad {
    pub name: String,
    /// 32 hex digits
    pub guid: String,
    /// -1..1
    pub axes: Vec<f32>,
    pub buttons: Vec<bool>,
    /// `HatState` bits (1 up, 2 right, 4 down, 8 left)
    pub hats: Vec<u8>,
}

/// `NavigationFlags`
pub const NAV_KEYBOARD: u8 = 0x01;
pub const NAV_GAMEPADS: u8 = 0x02;
pub const NAV_ALL: u8 = NAV_KEYBOARD | NAV_GAMEPADS;

/// The pressed keys and buttons, as the event loop reports them
#[derive(Default)]
pub struct Input {
    /// by nCine `Keys` value
    keys: Vec<bool>,
    /// the connected gamepads, in the order of their slots
    pub pads: Vec<PadState>,
    /// targets newly pressed since the last step (keys, buttons, axes past half way), for remapping
    pub fresh: Vec<u32>,
    /// the key presses since the last step, with the key repeats (`OnKeyPressed()`)
    pub key_events: Vec<u32>,
    /// the text typed since the last step (`OnTextInput()`)
    pub text: String,
    /// the gamepads' raw states, in the order of `pads`
    pub raw: Vec<RawPad>,
    /// the last step's pressed actions, for the analog dead zone's hysteresis
    prev_actions: u64,
}

thread_local! {
    static INPUT: RefCell<Input> = RefCell::new(Input::default());
}

/// The input state (the window's event loop writes it, the game and the menus read it)
pub fn with_input<R>(f: impl FnOnce(&mut Input) -> R) -> R {
    INPUT.with(|i| f(&mut i.borrow_mut()))
}

/// `SdlKeys::keySymValueToEnum()`: the nCine key of an SDL keycode
pub fn key_from_sdl(code: i32) -> Option<u32> {
    if code == 0 {
        return None;
    }
    KEY_TO_SDL.iter().position(|&c| c == code).map(|i| i as u32)
}

/// nCine `Keys` (by value) and the Windows virtual key codes scripts ask for (`jjKey`); a side's Shift, Ctrl
/// and Alt also count as the key without a side
const KEY_TO_VK: [(u8, u8); 114] = [
    (0, 0x08), // Backspace
    (1, 0x09), // Tab
    (2, 0x0d), // Return
    (3, 0x1b), // Escape
    (4, 0x20), // Space
    (5, 0xde), // Quote
    (6, 0xbb), // Plus
    (7, 0xbc), // Comma
    (8, 0xbd), // Minus
    (9, 0xbe), // Period
    (10, 0xbf), // Slash
    (11, 0x30), // D0
    (12, 0x31), // D1
    (13, 0x32), // D2
    (14, 0x33), // D3
    (15, 0x34), // D4
    (16, 0x35), // D5
    (17, 0x36), // D6
    (18, 0x37), // D7
    (19, 0x38), // D8
    (20, 0x39), // D9
    (21, 0xba), // Semicolon
    (22, 0xdb), // LeftBracket
    (23, 0xdc), // Backslash
    (24, 0xdd), // RightBracket
    (25, 0xc0), // Backquote
    (26, 0x41), // A
    (27, 0x42), // B
    (28, 0x43), // C
    (29, 0x44), // D
    (30, 0x45), // E
    (31, 0x46), // F
    (32, 0x47), // G
    (33, 0x48), // H
    (34, 0x49), // I
    (35, 0x4a), // J
    (36, 0x4b), // K
    (37, 0x4c), // L
    (38, 0x4d), // M
    (39, 0x4e), // N
    (40, 0x4f), // O
    (41, 0x50), // P
    (42, 0x51), // Q
    (43, 0x52), // R
    (44, 0x53), // S
    (45, 0x54), // T
    (46, 0x55), // U
    (47, 0x56), // V
    (48, 0x57), // W
    (49, 0x58), // X
    (50, 0x59), // Y
    (51, 0x5a), // Z
    (52, 0x2e), // Delete
    (53, 0x60), // NumPad0
    (54, 0x61), // NumPad1
    (55, 0x62), // NumPad2
    (56, 0x63), // NumPad3
    (57, 0x64), // NumPad4
    (58, 0x65), // NumPad5
    (59, 0x66), // NumPad6
    (60, 0x67), // NumPad7
    (61, 0x68), // NumPad8
    (62, 0x69), // NumPad9
    (63, 0x6e), // NumPadPeriod
    (64, 0x6f), // NumPadDivide
    (65, 0x6a), // NumPadMultiply
    (66, 0x6d), // NumPadMinus
    (67, 0x6b), // NumPadPlus
    (68, 0x0d), // NumPadEnter
    (70, 0x26), // Up
    (71, 0x28), // Down
    (72, 0x27), // Right
    (73, 0x25), // Left
    (74, 0x2d), // Insert
    (75, 0x24), // Home
    (76, 0x23), // End
    (77, 0x21), // PageUp
    (78, 0x22), // PageDown
    (79, 0x70), // F1
    (80, 0x71), // F2
    (81, 0x72), // F3
    (82, 0x73), // F4
    (83, 0x74), // F5
    (84, 0x75), // F6
    (85, 0x76), // F7
    (86, 0x77), // F8
    (87, 0x78), // F9
    (88, 0x79), // F10
    (89, 0x7a), // F11
    (90, 0x7b), // F12
    (91, 0x7c), // F13
    (92, 0x7d), // F14
    (93, 0x7e), // F15
    (94, 0x90), // NumLock
    (95, 0x14), // CapsLock
    (96, 0x91), // ScrollLock
    (97, 0x10), // RShift
    (97, 0xa1), // RShift
    (98, 0x10), // LShift
    (98, 0xa0), // LShift
    (99, 0x11), // RCtrl
    (99, 0xa3), // RCtrl
    (100, 0x11), // LCtrl
    (100, 0xa2), // LCtrl
    (101, 0x12), // RAlt
    (101, 0xa5), // RAlt
    (102, 0x12), // LAlt
    (102, 0xa4), // LAlt
    (103, 0x5c), // RSuper
    (104, 0x5b), // LSuper
    (105, 0x2c), // PrintScreen
    (106, 0x13), // Pause
    (107, 0x5d), // Menu
    (119, 0xbb), // Equals
];

/// `IInputManager::getKeyName()` (`SDL_GetKeyName()`)
pub fn key_name(key: u32) -> String {
    let code = KEY_TO_SDL.get(key as usize).copied().unwrap_or(0);
    sdl2::keyboard::Keycode::from_i32(code).map(|k| k.name()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        KEY_NAMES.get(key as usize).map_or_else(|| format!("#{key}"), |n| n.to_string())
    })
}

impl Input {
    pub fn key(&mut self, key: u32, down: bool) {
        let k = key as usize;
        if self.keys.len() <= k {
            self.keys.resize(KEY_TO_SDL.len().max(k + 1), false);
        }
        if down && !self.keys[k] {
            self.fresh.push(key);
        }
        self.keys[k] = down;
    }

    /// The keys held, as Windows virtual key codes
    pub fn virtual_keys(&self) -> std::collections::HashSet<u8> {
        KEY_TO_VK.iter().filter(|(k, _)| self.key_down(*k as u32)).map(|(_, v)| *v).collect()
    }

    /// Focus lost: nothing is held any more
    pub fn release_all(&mut self) {
        self.keys.iter_mut().for_each(|k| *k = false);
        for p in &mut self.pads {
            *p = PadState::default();
        }
    }

    /// A gamepad's new state (the fresh presses are noted)
    pub fn set_pad(&mut self, idx: usize, s: PadState) {
        if self.pads.len() <= idx {
            self.pads.resize(idx + 1, PadState::default());
        }
        let prev = self.pads[idx];
        for b in 0..button::COUNT {
            if s.buttons[b] && !prev.buttons[b] {
                self.fresh.push(button_target(idx as u32, b as u32));
            }
        }
        for a in 0..axis::COUNT {
            if s.axes[a].abs() > 0.5 && prev.axes[a].abs() <= 0.5 {
                self.fresh.push(axis_target(idx as u32, a as u32, s.axes[a] < 0.0));
            }
        }
        self.pads[idx] = s;
    }

    fn key_down(&self, key: u32) -> bool {
        self.keys.get(key as usize).copied().unwrap_or(false)
    }

    fn axis(&self, t: u32) -> Option<(u32, f32)> {
        let pad = self.pads.get(((t & GAMEPAD_INDEX_MASK) >> 16) as usize)?;
        let a = t & BUTTON_MASK;
        let v = *pad.axes.get(a as usize)?;
        Some((a, if t & GAMEPAD_NEGATIVE_MASK != 0 { -v } else { v }))
    }

    fn button(&self, t: u32, b: u32) -> bool {
        self.pads.get(((t & GAMEPAD_INDEX_MASK) >> 16) as usize).is_some_and(|p| p.buttons.get(b as usize).copied().unwrap_or(false))
    }

    /// `FetchProcessedInput()`: a player's pressed actions (gamepad ones also set the bit 32 up)
    #[cfg(test)]
    pub fn player_actions(&mut self, m: &Mappings, player: usize) -> u64 {
        self.player_input(m, player, true).0
    }

    /// `FetchProcessedInput()`: a player's pressed actions and `Movement` (the sticks' analog part included).
    /// Without `analog_as_buttons` (the weapon wheel is open) the sticks press no actions and only they move.
    pub fn player_input(&mut self, m: &Mappings, player: usize, analog_as_buttons: bool) -> (u64, (f32, f32)) {
        let mut result = 0u64;
        let (mut mx, mut my) = (0.0f32, 0.0f32);
        let Some(pm) = m.get(player) else { return (0, (0.0, 0.0)) };
        let digital = |i: usize, mx: &mut f32, my: &mut f32| {
            if analog_as_buttons {
                match i {
                    pa::LEFT => *mx = -1.0,
                    pa::RIGHT => *mx = 1.0,
                    pa::UP => *my = -1.0,
                    pa::DOWN => *my = 1.0,
                    _ => {}
                }
            }
        };
        for (i, targets) in pm.iter().enumerate().take(ACTION_COUNT) {
            let bits = (1u64 << i) | (1u64 << (32 + i));
            for &t in targets {
                if t & GAMEPAD_MASK != 0 {
                    if t & GAMEPAD_ANALOG_MASK != 0 {
                        if let Some((a, v)) = self.axis(t) {
                            let dz = if a >= axis::LEFT_TRIGGER {
                                TRIGGER_BUTTON_DEAD_ZONE
                            } else if self.prev_actions & bits != bits {
                                ANALOG_IN_BUTTON_DEAD_ZONE
                            } else {
                                ANALOG_OUT_BUTTON_DEAD_ZONE
                            };
                            if analog_as_buttons && v >= dz {
                                result |= bits;
                            }
                            if i < 4 && v > GAMEPAD_DEAD_ZONE {
                                match i {
                                    pa::LEFT => {
                                        if mx < GAMEPAD_DEAD_ZONE && -v < mx {
                                            mx = -v;
                                        }
                                    }
                                    pa::RIGHT => {
                                        if mx > -GAMEPAD_DEAD_ZONE && v > mx {
                                            mx = v;
                                        }
                                    }
                                    pa::UP => {
                                        if my < GAMEPAD_DEAD_ZONE && -v < my {
                                            my = -v;
                                        }
                                    }
                                    _ => {
                                        if my > -GAMEPAD_DEAD_ZONE && v > my {
                                            my = v;
                                        }
                                    }
                                }
                            }
                        }
                    } else if self.button(t, t & BUTTON_MASK) {
                        result |= bits;
                        digital(i, &mut mx, &mut my);
                        break;
                    }
                } else if self.key_down(t) {
                    result |= 1u64 << i;
                    digital(i, &mut mx, &mut my);
                    break;
                }
            }
        }
        if player == 0 {
            self.prev_actions = result;
        }
        // normalize both axes
        let norm = |v: f32| ((v.abs() - GAMEPAD_DEAD_ZONE) / (1.0 - GAMEPAD_DEAD_ZONE * 2.0)).clamp(0.0, 1.0).copysign(v);
        (result, (norm(mx), norm(my)))
    }

    /// `FetchNavigation()`: the menu actions of all players' mappings, plus Return (and Jump) to confirm and
    /// Delete as Change Weapon
    pub fn navigation(&self, m: &Mappings, flags: u8) -> u32 {
        let allow_gamepads = flags & NAV_GAMEPADS != 0;
        let allow_keyboard = flags & NAV_KEYBOARD != 0;
        let mut p = 0u32;
        for pm in m.iter().take(MAX_PLAYERS) {
            for (i, targets) in pm.iter().enumerate().take(COUNT_IN_MENU) {
                for &t in targets {
                    let hit = if t & GAMEPAD_MASK != 0 {
                        if !allow_gamepads {
                            false
                        } else if t & GAMEPAD_ANALOG_MASK != 0 {
                            self.axis(t).is_some_and(|(a, v)| {
                                v >= if a >= axis::LEFT_TRIGGER { TRIGGER_BUTTON_DEAD_ZONE } else { ANALOG_OUT_BUTTON_DEAD_ZONE }
                            })
                        } else {
                            match i {
                                pa::UP | pa::DOWN | pa::LEFT | pa::RIGHT => self.button(t, t & BUTTON_MASK),
                                pa::FIRE => self.button(t, button::A) || self.button(t, button::X),
                                pa::MENU => self.button(t, button::B) || self.button(t, button::START),
                                pa::CHANGE_WEAPON => self.button(t, button::Y),
                                _ => false,
                            }
                        }
                    } else {
                        allow_keyboard && self.key_down(t)
                    };
                    if hit {
                        p |= 1 << i;
                        break;
                    }
                }
            }
        }
        if p & (1 << pa::JUMP) != 0 {
            p |= 1 << pa::FIRE;
        }
        if allow_keyboard {
            if self.key_down(K_RETURN) || self.key_down(K_NUM_PAD_ENTER) {
                p |= 1 << pa::FIRE;
            }
            if self.key_down(K_DELETE) {
                p |= 1 << pa::CHANGE_WEAPON;
            }
        }
        p
    }
}

/// `GetResourceForButtonName()`: the menu's glyph of a gamepad button for the chosen labels (-1: none)
pub fn button_glyph(labels: u8, b: u32) -> i32 {
    const T: [[i32; button::COUNT]; 5] = [
        [40, 41, 42, 43, 49, 48, 50, 52, 55, 51, 54, 46, 47, 44, 45, 57, -1, -1, -1, -1, 74],
        [58, 59, 60, 61, 67, 66, 68, 52, 55, 69, 71, 64, 65, 62, 63, 73, -1, -1, -1, -1, 74],
        [103, 104, 105, 106, 112, 111, 113, 52, 55, 114, 116, 109, 110, 107, 108, 118, -1, -1, -1, -1, 119],
        [89, 90, 91, 92, 98, 97, 99, 52, 55, 100, 101, 95, 96, 93, 94, 102, -1, -1, -1, -1, 74],
        [75, 76, 77, 78, 84, 83, 85, 52, 55, 51, 54, 81, 82, 79, 80, 88, -1, -1, -1, -1, 74],
    ];
    T[(labels as usize).min(4)].get(b as usize).copied().unwrap_or(-1)
}

/// `GetResourceForAxisName()`: the glyph and the axis letter
pub fn axis_glyph(labels: u8, a: u32) -> (i32, &'static str) {
    match a {
        0 => (52, "X"),
        1 => (52, "Y"),
        2 => (55, "X"),
        3 => (55, "Y"),
        4 => ([53, 70, 115, 70, 86][(labels as usize).min(4)], ""),
        5 => ([56, 72, 117, 72, 87][(labels as usize).min(4)], ""),
        _ => (-1, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_defaults() {
        assert_eq!(KEY_TO_SDL[K_SPACE as usize], 0x20);
        assert_eq!(KEY_TO_SDL[K_LEFT as usize], 0x4000_0050);
        assert_eq!(key_from_sdl(0x76), Some(K_V));
        let m = defaults();
        assert_eq!(m.len(), MAX_PLAYERS);
        assert!(m.iter().all(|p| p.len() == ACTION_COUNT));
        let mut i = Input::default();
        i.key(K_SPACE, true);
        assert_eq!(i.player_actions(&m, 0), 1 << pa::FIRE);
        assert_eq!(i.navigation(&m, NAV_ALL), 1 << pa::FIRE);
        assert_eq!(i.navigation(&m, NAV_GAMEPADS), 0);
        i.key(K_SPACE, false);
        i.set_pad(0, PadState { buttons: { let mut b = [false; button::COUNT]; b[button::A as usize] = true; b }, axes: [0.0; 6] });
        assert_eq!(i.player_actions(&m, 0), (1 << pa::JUMP) | (1 << (32 + pa::JUMP)));
        let mut read = defaults();
        read[0][pa::MENU].clear();
        assert_eq!(from_config(&read)[0][pa::MENU], vec![K_ESCAPE]);
    }
}
