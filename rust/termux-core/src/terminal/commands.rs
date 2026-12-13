use super::*;

impl Terminal {
    fn arg(&self, i: usize, default: usize) -> usize {
        let n = self.args.get(i).copied().unwrap_or(-1);
        if n <= 0 { default } else { n as usize }
    }

    pub fn dec(&mut self, screens: &mut Screens, setting: bool, external: i32) {
        self.flag(mode(external), setting);
        match external {
            3 => {
                self.margins = Margins { left: 0, top: 0, right: self.cols, bottom: self.rows };
                self.flag(LR_MARGIN, false);
                self.clear(screens[self.active], 0, 0, self.cols, self.rows);
                self.place(0, 0);
            }
            6 if setting => self.position(0, 0),
            25 => self.events.push_back(Event::Cursor(setting)),
            69 if !setting => { self.margins.left = 0; self.margins.right = self.cols; }
            1048 => if setting { self.save(); } else { self.restore(); },
            47 | 1047 | 1049 if usize::from(setting) != self.active => {
                if setting { self.save(); }
                self.active = usize::from(setting);
                if !setting {
                    self.restore();
                    if screens[0].cols != self.cols || screens[0].rows != self.rows {
                        self.x = self.saved[0].x;
                        self.y = self.saved[0].y;
                    }
                }
                self.reflow(screens);
                if setting { self.clear(screens[1], 0, 0, self.cols, self.rows); }
            }
            _ => ()
        }
    }

    pub(super) fn private(&mut self, screens: &mut Screens, prefix: u8, b: u8) {
        if prefix == b'>' {
            if b == b'c' { self.write("\x1b[>41;320;0c"); }
            return;
        }
        match b {
            b'J' | b'K' => self.erase(screens, b == b'K', true),
            b'h' | b'l' => {
                for i in 0..=self.index { self.dec(screens, b == b'h', self.args[i]); }
            }
            b'n' if self.args[0] == 6 => self.write(format!("\x1b[?{};{};1R", self.y + 1, self.x + 1)),
            b's' | b'r' => {
                for i in 0..=self.index {
                    let external = self.args[i];
                    let flag = mode(external);
                    if flag == 0 { continue; }
                    if b == b's' {
                        self.saved_modes = (self.saved_modes & !flag) | (self.flags & flag);
                    } else { self.dec(screens, self.saved_modes & flag != 0, external); }
                }
            }
            b'$' => self.state = State::Intermediate(b'?'),
            _ => ()
        }
    }

    fn erase(&mut self, screens: &mut Screens, line: bool, selective: bool) {
        let kind = self.arg(0, 0);
        self.pending_wrap = false;
        if kind == 3 && !line && !selective {
            screens[0].clear_history();
            self.events.push_back(Event::ClearHistory);
            return;
        }
        if kind > 2 { return; }
        let top = if line || kind == 0 { self.y } else { 0 };
        let bottom = if line || kind == 1 { self.y + 1 } else { self.rows };
        let screen = &mut screens[self.active];
        for y in top..bottom {
            let start = if kind == 0 && y == self.y { self.x } else { 0 };
            let end = if kind == 1 && y == self.y { self.x + 1 } else { self.cols };
            if selective {
                let Some(row) = screen.line_mut(y as i32) else { continue; };
                for x in start..end {
                    if row.styles.get(x).is_some_and(|style| *style & PROTECT as i64 == 0) {
                        row.set(x, 32, self.style());
                    }
                }
            } else { self.clear(screen, start, y, end - start, 1); }
        }
    }

    fn shift_columns(&mut self, s: &mut Screen, insert: bool, all: bool) {
        let start = self.x;
        let end = if all { self.margins.right } else { self.cols };
        let available = end.saturating_sub(start);
        let amount = self.arg(0, 1).min(available);
        let rest = available - amount;
        let (y, h) = if all { (0, self.rows) } else { (self.y, 1) };
        if insert {
            s.copy(start, y, rest, h, start + amount, y);
            self.clear(s, start, y, amount, h);
        } else {
            s.copy(start + amount, y, rest, h, start, y);
            self.clear(s, start + rest, y, amount, h);
        }
        if !all { self.pending_wrap = false; }
    }

    fn shift_lines(&mut self, s: &mut Screen, b: u8) {
        let m = self.margins;
        let (x, y, width) = if b == b'T' { (m.left, m.top, m.right - m.left) }
            else { (0, self.y, self.cols) };
        let available = m.bottom.saturating_sub(y);
        let n = self.arg(0, 1).min(available);
        if b == b'M' {
            self.pending_wrap = false;
            s.copy(x, y + n, width, available - n, x, y);
            self.clear(s, x, y + available - n, width, n);
        } else {
            s.copy(x, y, width, available - n, x, y + n);
            self.clear(s, x, y, width, n);
        }
    }

    pub(super) fn csi(&mut self, screens: &mut Screens, b: u8) {
        let m = self.margins;
        let n = self.arg(0, 1);
        let (x, y) = (self.x, self.y);
        let s = &mut *screens[self.active];
        match b {
            b'!' | b'"' | b'\'' | b'$' | b'*' | b' ' => self.state = State::Intermediate(b),
            b'?' | b'>' => self.state = State::CsiPrefix(b),
            b'<' | b'=' => self.state = State::Ignore,
            b'@' | b'P' => self.shift_columns(s, b == b'@', false),
            b'A' => self.place(x, y.saturating_sub(n)),
            b'B' => self.place(x, y + n),
            b'C' | b'a' => self.place((x + n).min(m.right - 1), y),
            b'D' => self.place(x.saturating_sub(n).max(m.left), y),
            b'E' => self.position_absolute(0, y.saturating_add(n)),
            b'F' => self.position_absolute(0, y.saturating_sub(n)),
            b'G' => self.place(n - 1, y),
            b'H' | b'f' => self.position(self.arg(1, 1) - 1, n - 1),
            b'I' => self.place(self.tab(n), y),
            b'J' | b'K' => self.erase(screens, b == b'K', false),
            b'L' | b'M' => self.shift_lines(s, b),
            b'S' => for _ in 0..n { self.scroll(s); },
            b'T' if self.index == 0 => self.shift_lines(s, b),
            b'X' => {
                self.pending_wrap = false;
                self.clear(s, x, y, n.min(self.cols - x), 1);
            }
            b'Z' => self.x = (0..x).rev().filter(|&i| self.tabs[i]).nth(n - 1).unwrap_or(m.left).max(m.left),
            96 => self.position(n - 1, y),
            b'b' => if let Some(point) = self.last { for _ in 0..n { self.emit(s, point); } },
            b'c' if self.arg(0, 0) == 0 => self.write("\x1b[?64;1;2;4;6;9;15;18;21;22c"),
            b'd' => self.place(x, n - 1),
            b'e' => self.position_absolute(x, y.saturating_add(n)),
            b'g' => match self.arg(0, 0) {
                0 => self.tabs[x] = false,
                3 => self.tabs.fill(false),
                _ => ()
            },
            b'h' | b'l' if self.args[0] == 4 => self.insert = b == b'h',
            b'm' => { self.attrs.apply(&self.args[..=self.index], self.sub); }
            b'n' => match self.args[0] {
                5 => self.write("\x1b[0n"),
                6 => self.write(format!("\x1b[{};{}R", y + 1, x + 1)),
                _ => ()
            },
            b'r' => {
                self.margins.top = (n - 1).min(self.rows.saturating_sub(2));
                self.margins.bottom = self.arg(1, self.rows).max(self.margins.top + 2).min(self.rows);
                self.position(0, 0);
            }
            b's' if self.enabled(LR_MARGIN) => {
                self.margins.left = (n - 1).min(self.cols.saturating_sub(2));
                self.margins.right = self.arg(1, self.cols).max(self.margins.left + 1).min(self.cols);
                self.position(0, 0);
            }
            b's' => self.save(),
            b't' => self.window(),
            b'u' => self.restore(),
            _ => ()
        }
    }

    fn window(&mut self) {
        match self.args[0] {
            11 => self.write("\x1b[1t"),
            13 => self.write("\x1b[3;0;0t"),
            14 => self.write(format!("\x1b[4;{};{}t", self.rows as i64 * self.cell_h as i64, self.cols as i64 * self.cell_w as i64)),
            16 => self.write(format!("\x1b[6;{};{}t", self.cell_h, self.cell_w)),
            18 | 19 => self.write(format!("\x1b[{};{};{}t", self.args[0] - 10, self.rows, self.cols)),
            20 => self.write("\x1b]LIconLabel\x1b\\"),
            21 => self.write("\x1b]l\x1b\\"),
            22 => {
                if self.title_stack.len() == 20 { self.title_stack.pop_front(); }
                self.title_stack.push_back(self.title.clone());
            }
            23 => if let Some(title) = self.title_stack.pop_back() { self.set_title(title); },
            _ => ()
        }
    }

    pub(super) fn intermediate(&mut self, screens: &mut Screens, prefix: u8, b: u8) {
        let n = self.arg(0, 0);
        let s = &mut *screens[self.active];
        match (prefix, b) {
            (b'!', b'p') => self.reset(),
            (b'$', _) => self.rectangle(s, b),
            (b'"', b'q') => match n {
                0 | 2 => self.attrs.effect &= !PROTECT,
                1 => self.attrs.effect |= PROTECT,
                _ => ()
            },
            (b'\'', b'}' | b'~') => self.shift_columns(s, b == b'}', true),
            (b'?', b'p') => {
                let flag = mode(n as i32);
                let value = if matches!(n, 47 | 1047 | 1049) { 2 - self.active }
                    else if flag == 0 { 0 } else { 2 - usize::from(self.enabled(flag)) };
                self.write(format!("\x1b[?{n};{value}$y"));
            }
            (b' ', b'q') if n <= 6 => self.shape = n.saturating_sub(1) as i32 / 2,
            (b'*', b'x') if n <= 2 => self.flag(RECT, n == 2),
            _ => ()
        }
    }

    fn rectangle(&mut self, s: &mut Screen, b: u8) {
        let m = self.effective();
        let k = usize::from(b == b'x');
        let top = (self.arg(k, 1) - 1 + m.top).min(m.bottom);
        let left = (self.arg(k + 1, 1) - 1 + m.left).min(m.right);
        let bottom = (self.arg(k + 2, self.rows) + m.top).min(m.bottom);
        let right = (self.arg(k + 3, self.cols) + m.left).min(m.right);
        match b {
            b'v' => {
                let y = (self.arg(5, 1) - 1 + m.top).min(self.rows);
                let x = (self.arg(6, 1) - 1 + m.left).min(self.cols);
                let w = right.saturating_sub(left).min(self.cols - x);
                let h = bottom.saturating_sub(top).min(self.rows - y);
                s.copy(left, top, w, h, x, y);
            }
            b'{' | b'x' | b'z' => {
                let ch = if b == b'x' { self.args[0] } else { 32 };
                if !matches!(ch, 32..=126 | 160..=255) { return; }
                for y in top..bottom {
                    let Some(row) = s.line_mut(y as i32) else { continue; };
                    for x in left..right {
                        let style = if b == b'{' {
                            let Some(style) = row.styles.get(x).copied() else { continue; };
                            if style & PROTECT as i64 != 0 { continue; }
                            style
                        } else { self.style() };
                        row.set(x, ch, style);
                    }
                }
            }
            b'r' | b't' if self.index >= 4 => {
                let reverse = b == b't';
                for i in 4..=self.index {
                    let (bits, enable) = match self.args[i].max(0) {
                        0 => (csi::BOLD | csi::UNDERLINE | csi::BLINK | csi::INVERSE, reverse),
                        1 | 22 => (csi::BOLD, self.args[i] == 1),
                        4 | 24 => (csi::UNDERLINE, self.args[i] == 4),
                        5 | 25 => (csi::BLINK, self.args[i] == 5),
                        7 | 27 => (csi::INVERSE, self.args[i] == 7),
                        _ => continue,
                    };
                    if !reverse || enable {
                        s.effects(bits, enable, reverse, self.enabled(RECT), m.left as i32, m.right as i32,
                            top as i32, left as i32, bottom as i32, right as i32);
                    }
                }
            }
            _ => ()
        }
    }
}
