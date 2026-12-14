//! Bounded string controls. APC payloads are skipped without allocating them.
use super::*;
use std::fmt::Write;

pub(super) const CONTROL_LIMIT: usize = 16 * 1024;
const CLIPBOARD_LIMIT: usize = 140 * 1024;
const SIXEL: u8 = b'q';
const DROP_OSC: u8 = 0;

impl Terminal {
    fn append_control(&mut self, ch: char, osc: bool) -> bool {
        if self.control.len() + ch.len_utf8() > self.control_limit
            || self.control.try_reserve(ch.len_utf8()).is_err()
        {
            self.control.clear();
            self.multipart = None;
            // Preserve the legacy recovery point for unterminated ordinary sequences.
            self.state = if self.control_limit == CONTROL_LIMIT { State::Ground }
                else { State::String(if osc { DROP_OSC } else { b'_' }, false) };
            return false;
        }
        self.control.push(ch);
        true
    }

    pub(super) fn string_input(&mut self, kind: u8, escaped: bool, point: i32) {
        let osc = matches!(kind, b']' | DROP_OSC);
        if (escaped && point == 92) || (osc && point == 7) {
            self.state = State::Ground;
            let data = std::mem::take(&mut self.control);
            match kind {
                b']' => self.osc(&data, point == 7),
                b'P' => self.dcs(&data),
                SIXEL => if let Some(raster) = Raster::parse(data.as_bytes()) {
                    self.events.push_back(Event::Sixel(raster));
                },
                _ => ()
            }
            return;
        }
        self.state = State::String(kind, point == 27);
        if kind == b'_' || kind == DROP_OSC { return; }
        // An ESC followed by another ESC is payload (the last ESC may still start ST).
        // Bound that pending byte just like every other byte before appending it.
        if escaped && osc && !self.append_control('\x1b', osc) { return; }
        if point == 27 || (matches!(point, 10 | 13) && (!osc || self.control_limit == graphics::LIMIT)) { return; }
        if matches!(point, 24 | 26) {
            self.state = State::Ground;
            self.control = String::new();
            return;
        }
        if kind == b'P' && point == 113 && self.control.len() <= 48
            && self.control.bytes().all(|b| b == b';' || b.is_ascii_digit()) {
            self.control.clear();
            self.control_limit = graphics::LIMIT;
            self.state = State::String(SIXEL, false);
            return;
        }
        let ch = char::from_u32(point as u32).unwrap_or(char::REPLACEMENT_CHARACTER);
        if !self.append_control(ch, osc) { return; }
        if osc && ch == ';' {
            match self.control.as_str() {
                "52;" => self.control_limit = CLIPBOARD_LIMIT,
                "1337;" => self.control_limit = graphics::LIMIT,
                _ => ()
            }
        }
    }

    pub(super) fn set_title(&mut self, title: Option<String>) {
        if self.title != title {
            self.title = title.clone();
            self.events.push_back(Event::Title(title));
        }
    }

    fn osc(&mut self, input: &str, bell: bool) {
        let (selector, data) = input.split_once(';').unwrap_or((input, ""));
        let Ok(code) = selector.parse::<u16>() else { return; };
        if code != 1337 { self.multipart = None; }
        match code {
            0..=2 => self.set_title(Some(data.to_owned())),
            4 | 10..=12 | 104 | 110..=112 => {
                let ops = colors::operations(code, data, bell);
                if !ops.is_empty() { self.events.push_back(Event::Palette(ops)); }
            }
            52 => {
                let encoded = data.split_once(';').map_or(data, |(_, s)| s);
                if let Some(bytes) = graphics::decode(encoded) {
                    self.events.push_back(Event::Clipboard(String::from_utf8_lossy(&bytes).into_owned()));
                }
            }
            1337 => self.inline(data),
            _ => ()
        }
    }

    fn dcs(&mut self, data: &str) {
        if data == "$q\"p" {
            self.write("\x1bP1$r64;1\"p\x1b\\");
        } else if let Some(query) = data.strip_prefix("+q") {
            let mut response = String::new();
            for part in query.split(';') {
                if part.is_empty() || part.len() % 2 != 0 || !part.bytes().all(|b| b.is_ascii_hexdigit()) { continue; }
                let name: String = part.as_bytes().chunks_exact(2).map(|pair| {
                    let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                    (digit(pair[0]) * 16 + digit(pair[1])) as char
                }).collect();
                let capability = match name.as_str() {
                    "Co" | "colors" => Some("256".to_owned()),
                    "TN" | "name" => Some("xterm".to_owned()),
                    _ => crate::keys::termcap(&name, self.enabled(CURSOR_KEYS), self.enabled(KEYPAD)),
                };
                if let Some(value) = capability {
                    let _ = write!(response, "\x1bP1+r{part}=");
                    for b in value.bytes() { let _ = write!(response, "{b:02X}"); }
                } else { let _ = write!(response, "\x1bP0+r{part}"); }
                response.push_str("\x1b\\");
            }
            if !response.is_empty() { self.write(response); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Screen, NORMAL};

    #[test]
    fn repeated_osc_escape_bytes_stay_within_the_control_limit() {
        let (cols, rows) = (1, 1);
        let mut terminal = Terminal::new(cols, rows, 1, 1);
        let (mut main, mut alt) = (
            Screen::new(cols, rows, rows, NORMAL),
            Screen::new(cols, rows, rows, NORMAL),
        );
        let mut screens = [&mut main, &mut alt];

        // Exercise the two real limits through the parser. An oversized title
        // recovers immediately, while clipboard data is discarded through ST.
        for (prefix, limit, recovery) in [
            ("2;", CONTROL_LIMIT, State::Ground),
            ("52;c;", CLIPBOARD_LIMIT, State::String(DROP_OSC, false)),
        ] {
            for byte in b"\x1b]".iter().chain(prefix.as_bytes()) {
                terminal.process(&mut screens, *byte as i32);
            }
            assert_eq!(terminal.control_limit, limit);
            // The final ESC remains pending until the next byte arrives.
            for _ in prefix.len()..=limit {
                terminal.process(&mut screens, 27);
            }
            assert_eq!(terminal.control.len(), limit);
            assert_eq!(terminal.state, State::String(b']', true));
            terminal.process(&mut screens, 27);
            assert!(terminal.control.is_empty());
            assert_eq!(terminal.state, recovery);
            if recovery != State::Ground {
                for &byte in b"ignored\x1b\\" {
                    terminal.process(&mut screens, byte as i32);
                }
            }
            assert_eq!(terminal.state, State::Ground);
            assert!(terminal.events.is_empty());
        }
    }
}
