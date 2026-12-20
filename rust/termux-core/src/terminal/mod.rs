//! Stateful VT terminal. Parsing never calls Android while a screen is locked.
//! Events return to the Java host in stream order at control boundaries.
mod commands;
mod strings;
mod graphics;
pub mod colors;
use graphics::{Inline, Raster};
use crate::csi::{self, Rendition, MAX_ARGS};
use crate::screen::Screen;
use crate::width::zhiyu_wcwidth as width;

pub type Screens<'a> = [&'a mut Screen; 2];
const CURSOR_KEYS: i32 = 1;
const REVERSE: i32 = 1 << 1;
const ORIGIN: i32 = 1 << 2;
const WRAP: i32 = 1 << 3;
const CURSOR: i32 = 1 << 4;
const KEYPAD: i32 = 1 << 5;
const MOUSE: i32 = 1 << 6;
const MOTION: i32 = 1 << 7;
const FOCUS: i32 = 1 << 8;
const MOUSE_SGR: i32 = 1 << 9;
const BRACKETED: i32 = 1 << 10;
const LR_MARGIN: i32 = 1 << 11;
const RECT: i32 = 1 << 12;
const PROTECT: i32 = 1 << 7;
const INPUT_MODES: i32 = CURSOR_KEYS | KEYPAD | MOUSE | MOTION | FOCUS | MOUSE_SGR | BRACKETED;

fn mode(value: i32) -> i32 {
    match value {
        1 => CURSOR_KEYS, 5 => REVERSE, 6 => ORIGIN, 7 => WRAP, 25 => CURSOR,
        66 => KEYPAD, 69 => LR_MARGIN, 1000 => MOUSE, 1002 => MOTION,
        1004 => FOCUS, 1006 => MOUSE_SGR, 2004 => BRACKETED, _ => 0,
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum State {
    #[default]
    Ground,
    Escape, Pound, Charset(usize), Csi, CsiPrefix(u8), Intermediate(u8), Ignore,
    String(u8, bool),
}

#[derive(Clone, Copy)]
struct Saved {
    x: usize, y: usize, flags: i32, attrs: Rendition,
    graphics: [bool; 2], charset: usize,
}

impl Default for Saved {
    fn default() -> Self {
        Self { x: 0, y: 0, flags: WRAP | CURSOR, attrs: Rendition::default(),
            graphics: [false; 2], charset: 0 }
    }
}

#[derive(Clone, Copy)]
struct Margins { left: usize, top: usize, right: usize, bottom: usize }

#[derive(Debug, PartialEq)]
pub enum Event {
    Write(String), Bell, Cursor(bool), Reset, Title(Option<String>), Clipboard(String),
    Palette(Vec<colors::Op>), Sixel(Raster), Image(Inline), ClearHistory,
}

pub struct Terminal {
    pub cols: usize, pub rows: usize,
    pub cell_w: i32, pub cell_h: i32,
    pub x: usize, pub y: usize, pub active: usize,
    pub attrs: Rendition, pub flags: i32, pub shape: i32, pub scrolled: i32,
    pub events: std::collections::VecDeque<Event>,
    state: State, margins: Margins, args: [i32; MAX_ARGS], index: usize, sub: u32,
    saved: [Saved; 2], saved_modes: i32, insert: bool, pending_wrap: bool,
    tabs: Vec<bool>, graphics: [bool; 2], charset: usize, last: Option<i32>,
    control: String, control_limit: usize,
    title: Option<String>, title_stack: std::collections::VecDeque<Option<String>>,
    multipart: Option<graphics::Transfer>,
    foreground: i32,
    input_modes: std::collections::VecDeque<(i32, i32)>,
}

impl Terminal {
    pub fn new(cols: usize, rows: usize, cell_w: i32, cell_h: i32) -> Self {
        Self { cols, rows, cell_w, cell_h, x: 0, y: 0, active: 0, attrs: Rendition::default(),
            flags: WRAP | CURSOR, shape: -1, scrolled: 0, events: Default::default(), state: State::Ground,
            margins: Margins { left: 0, top: 0, right: cols, bottom: rows },
            args: [-1; MAX_ARGS], index: 0, sub: 0, saved: [Saved::default(); 2],
            saved_modes: WRAP | CURSOR, insert: false, pending_wrap: false,
            tabs: (0..cols).map(|i| i > 0 && i % 8 == 0).collect(),
            graphics: [false; 2], charset: 0, last: None, control: String::new(), control_limit: strings::CONTROL_LIMIT,
            title: None, title_stack: Default::default(), multipart: None, foreground: 0, input_modes: Default::default() }
    }

    /// A real PTY foreground-job transition changes protocol ownership.
    /// Activity pause/resume alone must not reset a live full-screen program.
    pub fn foreground(&mut self, group: i32, shell: i32) -> i32 {
        if group <= 0 || shell <= 0 || group == self.foreground { return self.flags; }
        if self.foreground > 0 {
            self.input_modes.retain(|(pid, _)| *pid != self.foreground);
            self.input_modes.push_back((self.foreground, self.flags & INPUT_MODES));
            if self.input_modes.len() > 32 { self.input_modes.pop_front(); }
            let restored = self.input_modes.iter().find(|(pid, _)| *pid == group)
                .map(|(_, flags)| *flags).unwrap_or(0);
            self.flags = (self.flags & !INPUT_MODES) | restored;
        }
        self.foreground = group;
        self.flags
    }

    pub fn reset(&mut self) {
        let mut fresh = Self::new(self.cols, self.rows, self.cell_w, self.cell_h);
        fresh.active = self.active;
        fresh.foreground = self.foreground;
        fresh.input_modes = std::mem::take(&mut self.input_modes);
        fresh.x = self.x;
        fresh.y = self.y;
        fresh.scrolled = self.scrolled;
        fresh.title = self.title.take();
        fresh.title_stack = std::mem::take(&mut self.title_stack);
        fresh.events = std::mem::take(&mut self.events);
        fresh.events.push_back(Event::Reset);
        *self = fresh;
    }

    fn enabled(&self, bit: i32) -> bool { self.flags & bit != 0 }
    fn flag(&mut self, bit: i32, on: bool) {
        if on {
            if bit == MOUSE { self.flags &= !MOTION; }
            if bit == MOTION { self.flags &= !MOUSE; }
            self.flags |= bit;
        } else { self.flags &= !bit; }
    }

    fn effective(&self) -> Margins {
        if self.enabled(ORIGIN) { self.margins } else {
            Margins { left: 0, top: 0, right: self.cols, bottom: self.rows }
        }
    }

    pub fn image_advance(&mut self, screens: &mut Screens, lines: i32, column: i32) {
        for _ in 0..lines.clamp(0, self.rows as i32) { self.newline(screens[self.active]); }
        if column >= 0 { self.place(column as usize, self.y); }
    }

    fn place(&mut self, x: usize, y: usize) {
        self.x = x.min(self.cols - 1);
        self.y = y.min(self.rows - 1);
        self.pending_wrap = false;
    }

    fn position(&mut self, x: usize, y: usize) {
        let m = self.effective();
        self.place((m.left + x).min(m.right - 1), (m.top + y).min(m.bottom - 1));
    }

    /// Place an absolute screen coordinate, clamped to the active origin region.
    fn position_absolute(&mut self, x: usize, y: usize) {
        let m = self.effective();
        self.place(x.clamp(m.left, m.right - 1), y.clamp(m.top, m.bottom - 1));
    }

    fn save(&mut self) {
        self.saved[self.active] = Saved { x: self.x, y: self.y, flags: self.flags,
            attrs: self.attrs, graphics: self.graphics, charset: self.charset };
    }

    fn restore(&mut self) {
        let s = self.saved[self.active];
        self.place(s.x, s.y);
        self.attrs = s.attrs;
        self.flags = (self.flags & !(WRAP | ORIGIN)) | (s.flags & (WRAP | ORIGIN));
        self.graphics = s.graphics;
        self.charset = s.charset;
    }

    fn style(&self) -> i64 { self.attrs.style() }
    fn write(&mut self, data: impl Into<String>) { self.events.push_back(Event::Write(data.into())); }
}

impl Rendition {
    fn style(self) -> i64 {
        let mut value = (self.effect & 0x1ff) as i64;
        for (color, shift, flag) in [(self.foreground, 40, 9), (self.background, 16, 10)] {
            if color as u32 >> 24 == 0xff {
                value |= (1 << flag) | (((color & 0xffffff) as i64) << shift);
            } else { value |= ((color & 0x1ff) as i64) << shift; }
        }
        value
    }
}

fn line_drawing(ch: i32) -> i32 {
    const SET: &[char] = &[' ', '◆', '▒', '␉', '␌', '\r', '␊', '°', '±', '\n', '␋',
        '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─', '⎼', '⎽', '├', '┤', '┴', '┬', '│',
        '≤', '≥', 'π', '≠', '£', '·'];
    match ch {
        48 => '█' as i32,
        95..=126 => SET[(ch - 95) as usize] as i32,
        _ => ch,
    }
}

impl Terminal {
    pub fn resize(&mut self, screens: &mut Screens, cols: usize, rows: usize, cell_w: i32, cell_h: i32) {
        self.cell_w = cell_w;
        self.cell_h = cell_h;
        if self.rows == rows && self.cols == cols { return; }
        if self.rows != rows {
            self.rows = rows;
            self.margins.top = 0;
            self.margins.bottom = rows;
        }
        if self.cols != cols {
            if self.cols < cols { self.tabs.extend((self.cols..cols).map(|x| x % 8 == 0)); }
            self.tabs.truncate(cols);
            self.cols = cols;
            self.margins.left = 0;
            self.margins.right = cols;
        }
        self.reflow(screens);
    }

    fn reflow(&mut self, screens: &mut Screens) {
        let screen = &mut screens[self.active];
        if screen.cols == self.cols && screen.rows == self.rows { return; }
        let limit = if self.active == 0 { screen.limit } else { self.rows };
        (self.x, self.y) = screen.resize(self.cols, self.rows, limit, (self.x, self.y),
            self.style(), self.active == 1);
    }

    fn clear(&self, screen: &mut Screen, x: usize, y: usize, w: usize, h: usize) {
        if w != 0 && h != 0 { screen.fill(x, y, w, h, 32, self.style()); }
    }

    fn scroll(&mut self, screen: &mut Screen) {
        self.scrolled = self.scrolled.saturating_add(1);
        let m = self.margins;
        if m.left == 0 && m.right == self.cols {
            screen.scroll(m.top, m.bottom, self.style());
        } else {
            screen.copy(m.left, m.top + 1, m.right - m.left, m.bottom - m.top - 1, m.left, m.top);
            self.clear(screen, m.left, m.bottom - 1, m.right - m.left, 1);
        }
    }

    pub fn newline(&mut self, screen: &mut Screen) {
        if self.y + 1 == self.margins.bottom {
            self.scroll(screen);
        } else if self.y + 1 < self.rows { self.y += 1; }
        self.pending_wrap = false;
    }

    fn tab(&self, mut count: usize) -> usize {
        for i in self.x + 1..self.margins.right {
            if self.tabs[i] {
                count -= 1;
                if count == 0 { return i; }
            }
        }
        self.margins.right - 1
    }

    fn emit(&mut self, screen: &mut Screen, point: i32) {
        self.last = Some(point);
        let ch = if self.graphics[self.charset] { line_drawing(point) } else { point };
        let w = width(ch).max(0) as usize;
        let auto = self.enabled(WRAP);
        let m = self.margins;
        // A glyph wider than the entire horizontal region cannot be wrapped into it.
        if w > 0 && w > m.right - m.left { return; }
        if self.x == m.right - 1 {
            if auto && ((self.pending_wrap && w == 1) || w == 2) {
                if let Some(line) = screen.line_mut(self.y as i32) { line.wrapped = true; }
                self.x = m.left;
                if self.y + 1 < m.bottom { self.y += 1; } else { self.scroll(screen); }
            } else if !auto && w == 2 { return; }
        }
        if self.insert && w > 0 && self.x + w < m.right {
            screen.copy(self.x, self.y, m.right - self.x - w, 1, self.x + w, self.y);
        }
        let x = self.x.saturating_sub(usize::from(w == 0 && !self.pending_wrap));
        if let Some(line) = screen.line_mut(self.y as i32) { line.set(x, ch, self.style()); }
        if auto && w > 0 { self.pending_wrap = self.x + w == m.right; }
        self.x = (self.x + w).min(m.right - 1);
    }
}

impl Terminal {
    fn start(&mut self) {
        self.state = State::Escape;
        self.args.fill(-1);
        self.index = 0;
        self.sub = 0;
    }

    pub fn process(&mut self, screens: &mut Screens, point: i32) {
        if point == -1 { self.emit(screens[self.active], 0xfffd); return; }
        if let State::String(kind, escaped) = self.state {
            self.string_input(kind, escaped, point);
            return;
        }
        match point {
            0 => return,
            7 => self.events.push_back(Event::Bell),
            8 => {
                if self.x == self.margins.left {
                    if self.y > 0 {
                        if let Some(previous) = screens[self.active].line_mut(self.y as i32 - 1) {
                            if previous.wrapped {
                                previous.wrapped = false;
                                self.place(self.margins.right - 1, self.y - 1);
                            }
                        }
                    }
                } else { self.place(self.x.saturating_sub(1), self.y); }
            }
            9 => self.x = self.tab(1),
            10..=12 => self.newline(screens[self.active]),
            13 => self.place(self.margins.left, self.y),
            14 => self.charset = 1,
            15 => self.charset = 0,
            24 | 26 => {
                if self.state != State::Ground {
                    self.state = State::Ground;
                    self.emit(screens[self.active], 127);
                }
            }
            27 => self.start(),
            _ => {
                let state = std::mem::take(&mut self.state);
                if state == State::Ground {
                    if point >= 32 { self.emit(screens[self.active], point); }
                    return;
                }
                let Ok(b) = u8::try_from(point) else { return; };
                match state {
                    State::Escape => self.escape(screens, b),
                    State::Pound if b == b'8' => {
                        screens[self.active].fill(0, 0, self.cols, self.rows, 69, self.style());
                    }
                    State::Charset(which) => self.graphics[which] = b == b'0',
                    State::Csi | State::CsiPrefix(_) => {
                        if !matches!(csi::push(&mut self.args, &mut self.index, &mut self.sub, point), csi::Parse::Unknown) {
                            self.state = state;
                        } else if let State::CsiPrefix(prefix) = state {
                            self.private(screens, prefix, b);
                        } else { self.csi(screens, b); }
                    }
                    State::Intermediate(prefix) => self.intermediate(screens, prefix, b),
                    State::Ignore if (0x20..=0x3f).contains(&b) => self.state = State::Ignore,
                    _ => ()
                }
            }
        }
    }

    fn escape(&mut self, screens: &mut Screens, b: u8) {
        let m = self.margins;
        match b {
            b'#' => self.state = State::Pound,
            b'(' | b')' => self.state = State::Charset(usize::from(b == b')')),
            b'6' | b'9' => {
                let left = b == b'6';
                if left && self.x > m.left { self.x -= 1; }
                else if !left && self.x + 1 < m.right { self.x += 1; }
                else {
                    let s = &mut screens[self.active];
                    let mut attrs = self.attrs;
                    attrs.effect = 0;
                    s.copy(m.left + usize::from(!left), m.top, m.right - m.left - 1, m.bottom - m.top,
                        m.left + usize::from(left), m.top);
                    s.fill(if left { m.left } else { m.right - 1 }, m.top, 1, m.bottom - m.top, 32, attrs.style());
                }
            }
            b'7' => self.save(), b'8' => self.restore(),
            b'c' => {
                self.reset();
                screens[0].clear_history();
                self.events.push_back(Event::ClearHistory);
                self.clear(screens[self.active], 0, 0, self.cols, self.rows);
                self.place(0, 0);
            }
            b'D' => self.newline(screens[self.active]),
            b'E' => { self.x = self.effective().left; self.newline(screens[self.active]); }
            b'F' => self.place(0, m.bottom - 1),
            b'H' => self.tabs[self.x] = true,
            b'M' => {
                if self.y <= m.top {
                    let s = &mut screens[self.active];
                    s.copy(m.left, m.top, m.right - m.left, m.bottom - m.top - 1, m.left, m.top + 1);
                    self.clear(s, m.left, m.top, m.right - m.left, 1);
                } else { self.y -= 1; }
            }
            b'P' | b']' | b'_' => {
                self.control.clear();
                self.control_limit = strings::CONTROL_LIMIT;
                self.state = State::String(b, false);
            }
            b'[' => self.state = State::Csi,
            b'=' | b'>' => self.flag(KEYPAD, b == b'='),
            _ => ()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(terminal: &mut Terminal, main: &mut Screen, alt: &mut Screen, input: &str) {
        let mut screens = [main, alt];
        for ch in input.chars() { terminal.process(&mut screens, ch as i32); }
    }

    fn make_screen(cols: usize, rows: usize) -> Screen {
        Screen::new(cols, rows, rows, crate::screen::NORMAL)
    }

    #[test]
    fn input_protocols_follow_jobs_without_clearing_screen_or_parser() {
        let mut t = Terminal::new(80, 24, 8, 16);
        t.foreground(100, 100);
        t.flags |= BRACKETED;
        t.foreground(200, 100);
        assert_eq!(t.flags & INPUT_MODES, 0);
        t.flags |= MOUSE | MOUSE_SGR | CURSOR_KEYS | KEYPAD | BRACKETED;
        let job = t.flags;
        t.x = 9; t.y = 3; t.active = 1;
        t.state = State::Csi;
        assert_eq!(t.foreground(200, 100), job);
        t.foreground(100, 100);
        assert_eq!(t.flags & INPUT_MODES, BRACKETED);
        assert_eq!((t.x, t.y, t.active, t.state), (9, 3, 1, State::Csi));
        assert_eq!(t.foreground(200, 100), job);
        assert_eq!(t.foreground(-1, 100), job);
        for group in 300..400 { t.foreground(group, 100); }
        assert!(t.input_modes.len() <= 32);
    }

    #[test]
    fn cursor_relative_sequences_respect_origin_margins_once() {
        let (cols, rows) = (8, 8);
        let (mut main, mut alt) = (make_screen(cols, rows), make_screen(cols, rows));
        let mut terminal = Terminal::new(cols, rows, 1, 1);
        feed(&mut terminal, &mut main, &mut alt,
            "\x1b[3;6r\x1b[?69h\x1b[3;7s\x1b[?6h");
        assert_eq!((terminal.x, terminal.y), (2, 2));

        feed(&mut terminal, &mut main, &mut alt, "\x1b[1;2H\x1b[E");
        assert_eq!((terminal.x, terminal.y), (2, 3));
        feed(&mut terminal, &mut main, &mut alt, "\x1b[F");
        assert_eq!((terminal.x, terminal.y), (2, 2));

        feed(&mut terminal, &mut main, &mut alt, "\x1b[1;2H\x1b[e");
        assert_eq!((terminal.x, terminal.y), (3, 3));
    }

    #[test]
    fn escape_f_moves_to_bottom_margin_left_corner() {
        let (cols, rows) = (8, 8);
        let (mut main, mut alt) = (make_screen(cols, rows), make_screen(cols, rows));
        let mut terminal = Terminal::new(cols, rows, 1, 1);
        feed(&mut terminal, &mut main, &mut alt, "\x1b[3;6r\x1b[5;6H\x1bF");
        assert_eq!((terminal.x, terminal.y), (0, 5));
    }

    #[test]
    fn wide_character_is_ignored_when_horizontal_region_is_too_narrow() {
        let (cols, rows) = (3, 3);
        let (mut main, mut alt) = (make_screen(cols, rows), make_screen(cols, rows));
        let mut terminal = Terminal::new(cols, rows, 1, 1);
        feed(&mut terminal, &mut main, &mut alt, "\x1b[?69h\x1b[1;1s枝");
        assert_eq!((terminal.x, terminal.y), (0, 0));
        assert_eq!(String::from_utf16(&main.line(0).unwrap().text).unwrap(), "   ");
        assert_eq!(String::from_utf16(&main.line(1).unwrap().text).unwrap(), "   ");
    }

    #[test]
    fn selective_erasure_ignores_columns_absent_from_a_resized_screen() {
        let (cols, rows) = (4, 1);
        let (mut main, mut alt) = (make_screen(2, rows), make_screen(cols, rows));
        let mut terminal = Terminal::new(cols, rows, 1, 1);
        feed(&mut terminal, &mut main, &mut alt,
            concat!("\x1b[?2J", "\x1b[1;1;1;4$", "{"));
    }
}
