//! Android KeyEvent to terminal sequences. Ordinary text is left to the IME.
const ALT: u32 = 1 << 31;
const CTRL: u32 = 1 << 30;
const SHIFT: u32 = 1 << 29;
const NUM_LOCK: u32 = 1 << 28;

/// Translate only committed characters. IME composition belongs to Android.
pub fn input(point: i32, control: bool, physical: bool) -> Option<char> {
    let mut ch = char::from_u32(point as u32)?;
    if control {
        ch = match ch {
            'a'..='z' | 'A'..='Z' => (ch as u8 & 0x1f) as char,
            ' ' | '2' => '\0',
            '[' | '3' => '\x1b',
            '\\' | '4' => '\x1c',
            ']' | '5' => '\x1d',
            '^' | '6' => '\x1e',
            '_' | '7' | '/' => '\x1f',
            '8' => '\x7f',
            other => other,
        };
    }
    // Some Bluetooth keyboards send modifier letters for these ASCII keys.
    if physical {
        ch = match ch {
            '\u{02dc}' => '~',
            '\u{02cb}' => '\x60',
            '\u{02c6}' => '^',
            other => other,
        };
    }
    Some(ch)
}

// android.view.KeyEvent keyCode values, checked against the SDK by the Java tests.
const UP: i32 = 19;
const DOWN: i32 = 20;
const LEFT: i32 = 21;
const RIGHT: i32 = 22;
const HOME: i32 = 122;
const END: i32 = 123;
const F1: i32 = 131;
const PAD0: i32 = 144;

pub fn termcap(cap: &str, cursor: bool, keypad: bool) -> Option<String> {
    let (code, mode) = match cap {
        "%i" => (RIGHT, SHIFT), "#2" => (HOME, SHIFT),
        "#4" => (LEFT, SHIFT), "*7" => (END, SHIFT),
        "kb" => (67, 0), "kd" => (DOWN, 0), "ku" => (UP, 0),
        "kh" | "K1" => (HOME, 0), "kl" => (LEFT, 0), "kr" => (RIGHT, 0),
        "K3" | "kP" => (92, 0), "K4" | "@7" => (END, 0),
        "K5" | "kN" => (93, 0), "kB" => (61, SHIFT), "kD" => (112, 0),
        "kDN" | "kF" => (DOWN, SHIFT), "kI" => (124, 0),
        "kR" | "kUP" => (UP, SHIFT), "@8" => (160, 0),
        _ => {
            let index = ["k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k;", "F1", "F2",
                "F3", "F4", "F5", "F6", "F7", "F8", "F9", "FA", "FB", "FC", "FD", "FE"]
                .iter().position(|&name| name == cap)?;
            (F1 + (index % 12) as i32, if index >= 12 { SHIFT } else { 0 })
        }
    };
    key(code, mode, cursor, keypad)
}

fn modified(prefix: &str, mode: u32, suffix: char) -> String {
    if mode == 0 || mode & !(SHIFT | CTRL | ALT) != 0 { return format!("{prefix}{suffix}"); }
    let modifier = 1 + u8::from(mode & SHIFT != 0) + 2 * u8::from(mode & ALT != 0)
        + 4 * u8::from(mode & CTRL != 0);
    format!("{prefix};{modifier}{suffix}")
}

pub fn key(code: i32, mode: u32, cursor: bool, keypad: bool) -> Option<String> {
    let num = mode & NUM_LOCK != 0;
    let mode = mode & !NUM_LOCK;
    let direction = |suffix: char| {
        if mode != 0 { modified("\x1b[1", mode, suffix) }
        else if cursor { format!("\x1bO{suffix}") }
        else { format!("\x1b[{suffix}") }
    };
    let pad = |regular: char, special: char| {
        if keypad { modified("\x1bO", mode, special) } else { regular.to_string() }
    };
    Some(match code {
        4 | 111 => "\x1b".into(),
        UP => direction('A'), DOWN => direction('B'), RIGHT => direction('C'), LEFT => direction('D'),
        HOME => direction('H'), END => direction('F'), 23 => "\r".into(),
        61 => if mode & SHIFT != 0 { "\x1b[Z" } else { "\t" }.into(),
        62 if mode & CTRL != 0 => "\0".into(),
        66 => if mode & ALT != 0 { "\x1b\r" } else { "\r" }.into(),
        67 => {
            let prefix = if mode & ALT != 0 { "\x1b" } else { "" };
            let erase = if mode & CTRL != 0 { '\x08' } else { '\x7f' };
            format!("{prefix}{erase}")
        }
        92 => modified("\x1b[5", mode, '~'), 93 => modified("\x1b[6", mode, '~'),
        112 => modified("\x1b[3", mode, '~'), 124 => modified("\x1b[2", mode, '~'),
        120 => "\x1b[32~".into(), 121 => "\x1b[34~".into(),
        F1..=134 => {
            let suffix = (b'P' + (code - F1) as u8) as char;
            if mode == 0 { format!("\x1bO{suffix}") } else { modified("\x1b[1", mode, suffix) }
        }
        135..=142 => {
            let prefix = ["\x1b[15", "\x1b[17", "\x1b[18", "\x1b[19", "\x1b[20", "\x1b[21", "\x1b[23", "\x1b[24"];
            modified(prefix[(code - 135) as usize], mode, '~')
        }
        143 if keypad => "\x1bOP".into(),
        PAD0..=153 if num || code == PAD0 + 5 => {
            let digit = (code - PAD0) as u8;
            pad((b'0' + digit) as char, (b'p' + digit) as char)
        }
        PAD0 => modified("\x1b[2", mode, '~'), 145 => direction('F'), 146 => direction('B'),
        147 => "\x1b[6~".into(), 148 => direction('D'), 150 => direction('C'),
        151 => direction('H'), 152 => direction('A'), 153 => "\x1b[5~".into(),
        154 => pad('/', 'o'), 155 => pad('*', 'j'), 156 => pad('-', 'm'), 157 => pad('+', 'k'),
        158 if num => if keypad { "\x1bOn" } else { "." }.into(),
        158 => modified("\x1b[3", mode, '~'), 159 => ",".into(),
        160 => pad('\n', 'M'), 161 => pad('=', 'X'),
        _ => return None,
    })
}

/// Convert clipboard newlines and remove ESC/C1 before adding our own delimiters.
pub fn paste(input: &str, bracketed: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(input.len() + 12);
    if bracketed { bytes.extend_from_slice(b"\x1b[200~"); }
    let mut previous_cr = false;
    for ch in input.chars() {
        match ch {
            '\x1b' | '\u{80}'..='\u{9f}' => continue,
            '\n' if previous_cr => (),
            '\n' => bytes.push(b'\r'),
            _ => bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
        }
        previous_cr = ch == '\r';
    }
    if bracketed { bytes.extend_from_slice(b"\x1b[201~"); }
    bytes
}

pub fn mouse(button: i32, x: i32, y: i32, pressed: bool, cols: i32, rows: i32,
             motion: bool, sgr: bool) -> Option<Vec<u8>> {
    if cols < 1 || rows < 1 || (button == 32 && !motion) { return None; }
    let (x, y) = (x.clamp(1, cols), y.clamp(1, rows));
    if sgr {
        let action = if pressed { 'M' } else { 'm' };
        Some(format!("\x1b[<{button};{x};{y}{action}").into_bytes())
    } else if x <= 223 && y <= 223 {
        let b = if pressed { button as u8 } else { 3 };
        Some(vec![27, b'[', b'M', b.wrapping_add(32), x as u8 + 32, y as u8 + 32])
    } else { None }
}
