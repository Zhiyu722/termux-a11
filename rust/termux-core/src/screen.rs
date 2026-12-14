//! Scrollback and screen rows. The deque contains only active history followed
//! by the visible rows. Android obtains read-only snapshots for rendering.
use crate::row::{self, Row};
use crate::width::zhiyu_wcwidth as width;
use std::collections::{HashSet, VecDeque};

pub const NORMAL: i64 = (256 << 40) | (257 << 16);
const BITMAP: i64 = 1 << 15;
const SPACE: u16 = 32;

#[derive(Clone)]
pub struct Line {
    pub text: Vec<u16>,
    pub styles: Vec<i64>,
    pub complex: bool,
    pub wrapped: bool,
    pub bitmap: bool,
}

impl Line {
    pub fn new(columns: usize, style: i64) -> Self {
        Self { text: vec![SPACE; columns], styles: vec![style; columns], complex: false,
            wrapped: false, bitmap: style & BITMAP != 0 }
    }

    fn reset(&mut self, style: i64) {
        self.text.resize(self.styles.len(), SPACE);
        self.text.fill(SPACE);
        self.styles.fill(style);
        self.complex = false;
        self.wrapped = false;
        self.bitmap = style & BITMAP != 0;
    }

    pub fn blank(&self) -> bool { self.text.iter().all(|&ch| ch == SPACE) }

    fn start(&self, col: usize) -> Option<usize> {
        let columns = self.styles.len();
        if !self.complex { return (col <= columns).then_some(col); }
        row::column_start(&self.text, self.text.len(), columns, col).ok()
    }

    pub fn set(&mut self, col: usize, ch: i32, style: i64) -> bool {
        if col >= self.styles.len() || char::from_u32(ch as u32).is_none() { return false; }
        if !self.complex && (32..=126).contains(&ch) {
            self.styles[col] = style;
            self.text[col] = ch as u16;
        } else {
            if width(ch) == 2 && col + 1 == self.styles.len() { return false; }
            let used = self.text.len();
            self.text.resize(used + 4, SPACE);
            let mut cells = Row { text: &mut self.text, styles: &mut self.styles, used,
                complex: self.complex, legacy_overwrite: false };
            let valid = cells.set(col, ch, style).is_ok();
            let size = cells.used;
            self.complex = cells.complex;
            self.text.truncate(size);
            if !valid { return false; }
        }
        self.bitmap |= style & BITMAP != 0;
        true
    }

    fn fill(&mut self, start: usize, end: usize, ch: i32, style: i64) -> bool {
        if start > end || end > self.styles.len() { return false; }
        let full = start == 0 && end == self.styles.len();
        if (32..=126).contains(&ch) && (full || !self.complex) {
            if full {
                self.text.resize(end, SPACE);
                self.complex = false;
                self.bitmap = false;
            }
            self.text[start..end].fill(ch as u16);
            self.styles[start..end].fill(style);
            self.bitmap |= style & BITMAP != 0;
        } else {
            for col in start..end {
                if !self.set(col, ch, style) { return false; }
            }
        }
        if end == self.styles.len() && ch == 32 { self.wrapped = false; }
        true
    }

    fn copy(&mut self, source: &Line, start: usize, end: usize, dest: usize) -> bool {
        if start > end || end > source.styles.len() || dest + (end - start) > self.styles.len() {
            return false;
        }
        if !self.complex && !source.complex {
            self.text[dest..dest + end - start].copy_from_slice(&source.text[start..end]);
            self.styles[dest..dest + end - start].copy_from_slice(&source.styles[start..end]);
            self.bitmap |= source.bitmap;
            return true;
        }
        let used = self.text.len();
        self.text.resize(used + source.text.len() + 2 * self.styles.len() + 4, SPACE);
        let mut cells = Row { text: &mut self.text, styles: &mut self.styles, used,
            complex: self.complex || source.complex, legacy_overwrite: false };
        let result = cells.copy(&source.text, source.styles.len(), Some(&source.styles), start, end, dest);
        let size = cells.used;
        self.complex = cells.complex;
        self.text.truncate(size);
        let Ok(bitmap) = result else { return false; };
        self.bitmap |= bitmap;
        true
    }
}

pub struct Screen {
    pub cols: usize,
    pub rows: usize,
    pub limit: usize,
    lines: VecDeque<Line>,
}

impl Screen {
    pub fn new(cols: usize, rows: usize, limit: usize, style: i64) -> Self {
        Self { cols, rows, limit: limit.max(rows), lines: (0..rows).map(|_| Line::new(cols, style)).collect() }
    }

    pub fn history(&self) -> usize { self.lines.len() - self.rows }

    pub fn line(&self, y: i32) -> Option<&Line> {
        self.lines.get(self.history().checked_add_signed(y as isize)?)
    }

    pub fn line_mut(&mut self, y: i32) -> Option<&mut Line> {
        let index = self.history().checked_add_signed(y as isize)?;
        self.lines.get_mut(index)
    }

    pub fn clear_history(&mut self) { self.lines.drain(..self.history()); }

    /// Keep the fixed rows above and below the scroll region in place.
    pub fn scroll(&mut self, top: usize, bottom: usize, style: i64) -> bool {
        if top >= bottom || bottom > self.rows { return false; }
        let history = self.history();
        if top != 0 {
            let Some(leaving) = self.lines.remove(history + top) else { return false; };
            self.lines.insert(history, leaving);
        }
        let blank = if self.lines.len() == self.limit {
            let Some(mut recycled) = self.lines.pop_front() else { return false; };
            recycled.reset(style);
            recycled
        } else { Line::new(self.cols, style) };
        self.lines.insert(self.lines.len() - (self.rows - bottom), blank);
        true
    }

    fn contains(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        x <= self.cols && y <= self.rows && w <= self.cols - x && h <= self.rows - y
    }

    pub fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, ch: i32, style: i64) -> bool {
        if !self.contains(x, y, w, h) { return false; }
        let first = self.history() + y;
        for i in first..first + h {
            if !self.lines[i].fill(x, x + w, ch, style) { return false; }
        }
        true
    }

    pub fn copy(&mut self, x: usize, y: usize, w: usize, h: usize, dx: usize, dy: usize) -> bool {
        if w == 0 || h == 0 { return true; }
        if !self.contains(x, y, w, h) || !self.contains(dx, dy, w, h) { return false; }
        let base = self.history();
        for offset in 0..h {
            let i = if dy > y { h - offset - 1 } else { offset };
            let source = self.lines[base + y + i].clone();
            if !self.lines[base + dy + i].copy(&source, x, x + w, dx) { return false; }
        }
        true
    }

    pub fn effects(&mut self, bits: i32, enable: bool, reverse: bool, rect: bool,
                   lm: i32, rm: i32, top: i32, left: i32, bottom: i32, right: i32) {
        let mask = (bits & 0x1ff) as i64;
        for y in top.max(0)..bottom.min(self.rows as i32) {
            let a = (if rect || y == top { left } else { lm }).max(0) as usize;
            let b = (if rect || y == bottom - 1 { right } else { rm }).clamp(0, self.cols as i32) as usize;
            if a >= b { continue; }
            let i = self.history() + y as usize;
            for style in &mut self.lines[i].styles[a..b] {
                if *style & BITMAP != 0 { continue; }
                if reverse { *style ^= mask; } else if enable { *style |= mask; } else { *style &= !mask; }
            }
        }
    }

    pub fn bitmaps(&self) -> HashSet<i32> {
        self.lines.iter().filter(|line| line.bitmap).flat_map(|line| line.styles.iter())
            .filter(|&&style| style & BITMAP != 0).map(|&style| ((style >> 16) & 0xffff) as i32).collect()
    }

    pub fn selected(&self, x1: i32, y1: i32, x2: i32, y2: i32, join: bool, full: bool) -> Vec<u16> {
        let mut result = Vec::new();
        let first = y1.max(-(self.history() as i32));
        let last = y2.min(self.rows as i32 - 1);
        for y in first..=last {
            let Some(line) = self.line(y) else { continue; };
            let left = if y == first { x1.max(0) as usize } else { 0 };
            let right = if y == last { (x2.saturating_add(1).max(0) as usize).min(self.cols) } else { self.cols };
            let start = line.start(left).unwrap_or(line.text.len());
            let mut end = line.start(right).unwrap_or(line.text.len());
            // Selecting one cell of a wide character includes its complete text.
            if end == start && right > left && right < self.cols {
                end = line.start(right + 1).unwrap_or(end);
            }
            let mut visible = end;
            if !line.wrapped || right != self.cols {
                while visible > start && line.text[visible - 1] == SPACE { visible -= 1; }
            }
            if start < visible { result.extend_from_slice(&line.text[start..visible]); }
            if y < last && !(join && line.wrapped) && !(full && visible == end) { result.push(10); }
        }
        result
    }

    pub fn word(&self, x: i32, y: i32) -> Vec<u16> {
        let Some(current) = self.line(y) else { return vec![]; };
        let Some(pos) = current.start(x as usize) else { return vec![]; };
        if pos >= current.text.len() || current.text[pos] == SPACE { return vec![]; }
        let mut start = self.history().saturating_add_signed(y as isize);
        let mut end = start;
        let mut left = pos;
        let mut right = pos;
        // Walk only the touched word, preserving surrogate pairs and combining marks.
        loop {
            let line = &self.lines[start];
            while left > 0 && line.text[left - 1] != SPACE { left -= 1; }
            if left != 0 || start == 0 || self.lines[start - 1].text.last() == Some(&SPACE) { break; }
            start -= 1;
            left = self.lines[start].text.len();
        }
        loop {
            let line = &self.lines[end];
            while right < line.text.len() && line.text[right] != SPACE { right += 1; }
            if right < line.text.len() || end + 1 == self.lines.len() { break; }
            end += 1;
            right = 0;
        }
        let mut text = Vec::new();
        for row in start..=end {
            let line = &self.lines[row].text;
            let a = if row == start { left } else { 0 };
            let b = if row == end { right } else { line.len() };
            text.extend_from_slice(&line[a..b]);
        }
        text
    }

    pub fn resize(&mut self, cols: usize, rows: usize, limit: usize, cursor: (usize, usize),
                  style: i64, alt: bool) -> (usize, usize) {
        let limit = if alt { rows } else { limit.max(rows) };
        if cols == self.cols {
            let mut y = cursor.1;
            if rows < self.rows {
                let mut shift = self.rows - rows;
                for old_y in (y.saturating_add(1)..self.rows).rev() {
                    if shift == 0 { break; }
                    if self.lines[self.history() + old_y].blank() { shift -= 1; }
                }
                let discard = self.rows - rows - shift;
                self.lines.truncate(self.lines.len() - discard);
                y = y.saturating_sub(shift);
            } else {
                let restore = (rows - self.rows).min(self.history());
                self.lines.extend((self.rows + restore..rows).map(|_| Line::new(cols, style)));
                y += restore;
            }
            self.limit = limit;
            self.rows = rows;
            while self.lines.len() > limit { self.lines.pop_front(); }
            return (cursor.0.min(cols - 1), y.min(rows - 1));
        }
        let mut next = Screen::new(cols, rows, limit, style);
        let cursor_index = self.history() + cursor.1;
        let mut position = None;
        let mut col = 0;
        let mut row = 0;
        let mut skips = 0;
        for (index, line) in self.lines.iter().enumerate() {
            if index != cursor_index && line.blank() { skips += 1; continue; }
            while skips > 0 {
                next.advance(&mut row, &mut position, style);
                col = 0;
                skips -= 1;
            }
            let mut until = line.text.len();
            if !line.wrapped {
                while until > 0 && line.text[until - 1] == SPACE { until -= 1; }
                if index == cursor_index {
                    let caret = line.start(cursor.0).unwrap_or(0);
                    until = until.max((caret + 1).min(line.text.len()));
                }
            }
            let (mut old_col, mut offset, mut cell_style) = (0, 0, style);
            while offset < until {
                let Ok((ch, n)) = row::point(&line.text, offset) else { break; };
                offset += n;
                let w = width(ch).max(0) as usize;
                if w > 0 { cell_style = line.styles.get(old_col).copied().unwrap_or(style); }
                if col + w > cols {
                    let i = next.history() + row;
                    next.lines[i].wrapped = true;
                    next.advance(&mut row, &mut position, style);
                    col = 0;
                }
                let i = next.history() + row;
                next.lines[i].set(col.saturating_sub(usize::from(w == 0)), ch, cell_style);
                if w > 0 {
                    if index == cursor_index && (old_col..old_col + w).contains(&cursor.0) {
                        position = Some((col + cursor.0 - old_col, row));
                    }
                    old_col += w;
                    col += w;
                }
            }
            if !line.wrapped && index + 1 < self.lines.len() {
                next.advance(&mut row, &mut position, style);
                col = 0;
            }
        }
        *self = next;
        let (x, y) = position.unwrap_or((0, 0));
        (x.min(cols - 1), y.min(rows - 1))
    }

    fn advance(&mut self, row: &mut usize, cursor: &mut Option<(usize, usize)>, style: i64) {
        if *row == self.rows - 1 {
            self.scroll(0, self.rows, style);
            *cursor = cursor.and_then(|(x, y)| y.checked_sub(1).map(|r| (x, r)));
        } else { *row += 1; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(s: &Screen, y: i32) -> String { String::from_utf16(&s.line(y).unwrap().text).unwrap() }

    #[test]
    fn wide_write_replaces_both_cells_including_combining_marks() {
        let mut screen = Screen::new(5, 2, 3, NORMAL);
        for y in 0..2 {
            let line = screen.line_mut(y).unwrap();
            assert!(line.set(1, 'a' as i32, NORMAL));
            assert!(line.set(1, 0x308, NORMAL));
            assert!(line.set(2, '𝄞' as i32, NORMAL));
            assert!(line.set(2, 0x301, NORMAL));
            assert!(line.set(2, 0x308, NORMAL));
            assert!(line.set(3, 'e' as i32, NORMAL));
            assert!(line.set(3, 0x301, NORMAL));
        }
        assert!(screen.line_mut(0).unwrap().set(1, '中' as i32, NORMAL));
        assert_eq!(text(&screen, 0), " 中e\u{301} ");
        assert!(screen.copy(1, 0, 2, 1, 1, 1));
        assert_eq!(text(&screen, 1), " 中e\u{301} ");
        assert!(screen.line_mut(1).unwrap().set(2, 'X' as i32, NORMAL));
        assert_eq!(text(&screen, 1), "  Xe\u{301} ");
    }

    #[test]
    fn compact_line_with_wide_glyph_can_be_shifted() {
        let mut screen = Screen::new(5, 2, 3, NORMAL);
        let line = screen.line_mut(0).unwrap();
        line.set(0, '枝' as i32, NORMAL);
        line.set(2, 'c' as i32, NORMAL);
        line.set(3, 'e' as i32, NORMAL);
        assert_eq!(line.text.len(), 4);
        assert!(screen.copy(1, 0, 4, 1, 0, 0));
        assert_eq!(text(&screen, 0), " ce  ");
    }

    #[test]
    fn bounded_history_keeps_fixed_rows() {
        let mut screen = Screen::new(2, 4, 6, NORMAL);
        assert_eq!(screen.lines.len(), 4);
        for y in 0..4 { screen.fill(0, y, 2, 1, 65 + y as i32, NORMAL); }
        for ch in 69..=72 {
            assert!(screen.scroll(1, 3, NORMAL));
            screen.fill(0, 2, 2, 1, ch, NORMAL);
        }
        assert_eq!(screen.history(), 2);
        assert_eq!(text(&screen, -2), "EE");
        assert_eq!(text(&screen, -1), "FF");
        assert_eq!(text(&screen, 0), "AA");
        assert_eq!(text(&screen, 1), "GG");
        assert_eq!(text(&screen, 2), "HH");
        assert_eq!(text(&screen, 3), "DD");
        screen.clear_history();
        assert_eq!(screen.history(), 0);
        assert_eq!(text(&screen, 0), "AA");
    }

    #[test]
    fn resize_retains_text_past_cursor_and_live_images() {
        let mut screen = Screen::new(8, 3, 50_000, NORMAL);
        screen.fill(0, 0, 6, 1, 88, NORMAL);
        screen.line_mut(0).unwrap().set(3, 43, (7 << 16) | BITMAP);
        assert_eq!(screen.resize(5, 3, 50_000, (1, 0), NORMAL, false), (1, 0));
        assert_eq!(text(&screen, 0), "XXX+X");
        assert_eq!(text(&screen, 1), "X    ");
        assert!(screen.bitmaps().contains(&7));
        assert_eq!(screen.lines.len(), 3);
    }
}
