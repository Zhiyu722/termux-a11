//! UTF-16 row mutation. Arrays are borrowed from the Java renderer for this call.
//! No allocation, locks, I/O or Java callbacks occur while JNI pins the arrays.
use crate::width::zhiyu_wcwidth as width;
const MAX_COMBINING: usize = 15;
struct Row<'a> {
    text: &'a mut [u16],
    styles: &'a mut [i64],
    used: usize,
    complex: bool,
}
impl Row<'_> {
    fn point(&self, index: usize) -> Result<(i32, usize), i64> {
        let first = *self.text.get(index).ok_or(-4i64)?;
        if (0xd800..=0xdbff).contains(&first) {
            let second = *self.text.get(index + 1).ok_or(-4i64)?;
            Ok((((first as i32 - 0xd800) << 10) + second as i32 - 0xdc00 + 0x10000, 2))
        } else { Ok((first as i32, 1)) }
    }
    fn start(&self, column: usize) -> Result<usize, i64> {
        if column == self.styles.len() { return Ok(self.used); }
        let (mut index, mut current) = (0, 0);
        while index < self.used {
            let (point, length) = self.point(index)?;
            let w = width(point);
            let mut next = index + length;
            if w > 0 {
                current += w as usize;
                if current == column {
                    while next < self.used {
                        let (p, n) = self.point(next)?;
                        if width(p) > 0 { break; }
                        next += n;
                    }
                    return Ok(next);
                }
                if current > column { return Ok(index); }
            }
            index = next;
        }
        Err(-4)
    }
    fn wide_at(&self, column: usize) -> Result<bool, i64> {
        let (mut index, mut current) = (0, 0);
        while index < self.used {
            let (p, n) = self.point(index)?;
            index += n;
            let w = width(p);
            if w > 0 {
                if current == column && w == 2 { return Ok(true); }
                current += w as usize;
                if current > column { return Ok(false); }
            }
        }
        Ok(false)
    }
    fn resize_cell(&mut self, start: usize, old: usize, new: usize) -> Result<(), i64> {
        let old_end = start.checked_add(old).ok_or(-4i64)?;
        let new_end = start.checked_add(new).ok_or(-4i64)?;
        if old_end > self.used || new_end > self.text.len() { return Err(-4); }
        let used = new_end.checked_add(self.used - old_end).ok_or(-4i64)?;
        if used > self.text.len() { return Err(-4); }
        self.text.copy_within(old_end..self.used, new_end);
        self.used = used;
        Ok(())
    }
    fn set(&mut self, mut column: usize, point: i32, style: i64) -> Result<(), i64> {
        if column >= self.styles.len() { return Err(-1); }
        if !(0..=0x10ffff).contains(&point) { return Err(-3); }
        self.styles[column] = style;
        let new_width = width(point);
        if !self.complex {
            if point >= 0x10000 || new_width != 1 { self.complex = true; }
            else { self.text[column] = point as u16; return Ok(()); }
        }
        let combining = new_width <= 0;
        let second_half = column > 0 && self.wide_at(column - 1)?;
        if combining {
            if second_half { column -= 1; }
        } else {
            if second_half { self.set(column - 1, 32, style)?; }
            if new_width == 2 && self.wide_at(column + 1)? { self.set(column + 1, 32, style)?; }
        }
        let start = self.start(column)?;
        let old_width = width(self.point(start)?.0);
        let old_end = if column + (old_width as usize) < self.styles.len() {
            self.start(column + old_width as usize)?
        } else { self.used };
        let old_length = old_end.checked_sub(start).ok_or(-4i64)?;
        if combining {
            let (mut count, mut index) = (0, start);
            while index < old_end {
                let (p, n) = self.point(index)?;
                if width(p) <= 0 { count += 1; }
                index += n;
            }
            if count >= MAX_COMBINING { return Ok(()); }
        }
        let units = if point >= 0x10000 { 2 } else { 1 };
        let new_length = units + if combining { old_length } else { 0 };
        self.resize_cell(start, old_length, new_length)?;
        let destination = start + if combining { old_length } else { 0 };
        if units == 2 {
            self.text[destination] = ((point - 0x10000) >> 10) as u16 + 0xd800;
            self.text[destination + 1] = ((point - 0x10000) & 0x3ff) as u16 + 0xdc00;
        } else { self.text[destination] = point as u16; }
        let next = start + new_length;
        if old_width == 2 && new_width == 1 {
            self.resize_cell(next, 0, 1)?;
            self.text[next] = 32;
        } else if old_width == 1 && new_width == 2 {
            if column == self.styles.len() - 1 { return Err(-2); }
            if column == self.styles.len() - 2 { self.used = next; }
            else { let n = self.point(next)?.1; self.resize_cell(next, n, 0)?; }
        }
        Ok(())
    }
}
/// Pointers must be valid, disjoint, exclusively writable slices for the call.
#[no_mangle]
pub unsafe extern "C" fn zhiyu_row_set_char(
    text: *mut u16, capacity: usize, styles: *mut i64, columns: usize,
    used: usize, complex: bool, column: i32, point: i32, style: i64,
) -> i64 {
    if text.is_null() || styles.is_null() || used > capacity || columns > capacity { return -4; }
    let mut row = Row {
        text: std::slice::from_raw_parts_mut(text, capacity),
        styles: std::slice::from_raw_parts_mut(styles, columns), used, complex,
    };
    match row.set(column as usize, point, style) {
        Ok(()) => row.used as i64 | ((row.complex as i64) << 32),
        Err(error) => error,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wide_and_combining_overwrite() {
        let mut text = [32u16; 48]; let mut styles = [0i64; 8];
        let mut row = Row { text: &mut text, styles: &mut styles, used: 8, complex: false };
        row.set(1, 0x679c, 7).unwrap(); row.set(2, 0x308, 9).unwrap();
        assert_eq!(&row.text[..4], &[32, 0x679c, 0x308, 32]);
        assert_eq!(row.used, 8);
        row.set(2, 65, 3).unwrap();
        assert_eq!(&row.text[..4], &[32, 32, 65, 32]);
        assert_eq!(row.used, 8); assert_eq!(row.styles[1], 3);
    }
    #[test]
    fn combining_limit_and_supplementary() {
        let mut text = [32u16; 48]; let mut styles = [0i64; 8];
        let mut row = Row { text: &mut text, styles: &mut styles, used: 8, complex: false };
        row.set(0, 0x1d11e, 0).unwrap();
        for _ in 0..100 { row.set(0, 0x308, 0).unwrap(); }
        assert_eq!(row.used, 24); assert_eq!(row.start(1), Ok(17));
        row.set(0, 65, 0).unwrap(); assert_eq!(row.used, 8);
    }
}
