//! UTF-16 row mutation for the terminal screen and Java renderer snapshots.
//! No allocation, locks, I/O or Java callbacks occur while JNI pins the arrays.
use crate::width::zhiyu_wcwidth as width;
const MAX_COMBINING: usize = 15;
pub(crate) struct Row<'a> {
    pub(crate) text: &'a mut [u16],
    pub(crate) styles: &'a mut [i64],
    pub(crate) used: usize,
    pub(crate) complex: bool,
    /// Java TerminalRow only removes the next base character when writing a wide glyph.
    /// The live screen replaces both complete cells, including any combining marks.
    pub(crate) legacy_overwrite: bool,
}
pub(crate) fn point(text: &[u16], index: usize) -> Result<(i32, usize), i64> {
    let first = *text.get(index).ok_or(-4i64)?;
    if (0xd800..=0xdbff).contains(&first) {
        let second = *text.get(index + 1).ok_or(-4i64)?;
        Ok((((first as i32 - 0xd800) << 10) + second as i32 - 0xdc00 + 0x10000, 2))
    } else { Ok((first as i32, 1)) }
}
pub(crate) fn column_start(text: &[u16], used: usize, columns: usize, column: usize) -> Result<usize, i64> {
    if column > columns || used > text.len() { return Err(-1); }
    if column == columns { return Ok(used); }
    let (mut index, mut current) = (0, 0);
    while index < used {
        let (codepoint, length) = point(text, index)?;
        let w = width(codepoint);
        let mut next = index + length;
        if w > 0 {
            current += w as usize;
            if current == column {
                while next < used {
                    let (p, n) = point(text, next)?;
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
fn wide_at(text: &[u16], used: usize, column: usize) -> Result<bool, i64> {
    let (mut index, mut current) = (0, 0);
    while index < used {
        let (p, n) = point(text, index)?;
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
impl Row<'_> {
    fn point(&self, index: usize) -> Result<(i32, usize), i64> { point(self.text, index) }
    fn start(&self, column: usize) -> Result<usize, i64> {
        column_start(self.text, self.used, self.styles.len(), column)
    }
    fn wide_at(&self, column: usize) -> Result<bool, i64> { wide_at(self.text, self.used, column) }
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
    pub(crate) fn set(&mut self, mut column: usize, point: i32, style: i64) -> Result<(), i64> {
        if column >= self.styles.len() { return Err(-1); }
        if !(0..=0x10ffff).contains(&point) { return Err(-3); }
        let new_width = width(point);
        // Reject the placement before changing styles or breaking a previous wide glyph.
        if new_width == 2 && column + 1 == self.styles.len() { return Err(-2); }
        self.styles[column] = style;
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
        let span = (if self.legacy_overwrite { old_width } else { old_width.max(new_width) }) as usize;
        let old_end = if column + span < self.styles.len() {
            self.start(column + span)?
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
        } else if self.legacy_overwrite && old_width == 1 && new_width == 2 {
            if column == self.styles.len() - 2 { self.used = next; }
            else { let n = self.point(next)?.1; self.resize_cell(next, n, 0)?; }
        }
        Ok(())
    }

    /// For a Java self-copy the text is a snapshot but styles are read live.
    pub(crate) fn copy(&mut self, source: &[u16], source_columns: usize, source_styles: Option<&[i64]>,
                       from: usize, to: usize, destination: usize) -> Result<bool, i64> {
        let (mut sx, mut dx) = (from, destination);
        let mut index = column_start(source, source.len(), source_columns, sx)?;
        let end = column_start(source, source.len(), source_columns, to)?;
        let mut second_half = sx > 0 && wide_at(source, source.len(), sx - 1)?;
        let (mut previous_width, mut bitmap) = (0, false);
        while index < end {
            let (mut p, n) = point(source, index)?;
            index += n;
            if second_half { p = 32; second_half = false; }
            let w = width(p);
            if w > 0 {
                sx += previous_width;
                dx += previous_width;
                previous_width = w as usize;
            }
            let style = match source_styles {
                Some(styles) => *styles.get(sx).ok_or(-1i64)?,
                None => *self.styles.get(sx).ok_or(-1i64)?,
            };
            self.set(dx, p, style)?;
            bitmap |= (style & (1 << 15)) != 0;
        }
        Ok(bitmap)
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
        styles: std::slice::from_raw_parts_mut(styles, columns), used, complex, legacy_overwrite: true,
    };
    match row.set(column as usize, point, style) {
        Ok(()) => row.used as i64 | ((row.complex as i64) << 32),
        Err(error) => error,
    }
}
/// Copy a column interval using a stable UTF-16 snapshot for self-copy.
/// Non-self source slices must be disjoint from both destination slices.
/// For self-copy, source_styles must be null and styles are read live from the
/// destination, matching the existing Java copy order.
#[no_mangle]
pub unsafe extern "C" fn zhiyu_row_copy(
    text: *mut u16, capacity: usize, styles: *mut i64, columns: usize,
    used: usize, complex: bool, source: *const u16, source_capacity: usize,
    source_used: usize, source_columns: usize, source_styles: *const i64,
    source_complex: bool, from: i32, to: i32, destination: i32,
) -> i64 {
    if text.is_null() || styles.is_null() || source.is_null() || used > capacity
        || columns > capacity || source_used > source_capacity
        // A wide glyph occupies two columns but can use one UTF-16 unit.
        // The style slice is sized by columns, the text slice by source_used.
        || from < 0 || to < from
        || to as usize > source_columns || destination < 0 { return -1; }
    let source = std::slice::from_raw_parts(source, source_used);
    let source_styles = if source_styles.is_null() { None }
        else { Some(std::slice::from_raw_parts(source_styles, source_columns)) };
    let mut row = Row {
        text: std::slice::from_raw_parts_mut(text, capacity),
        styles: std::slice::from_raw_parts_mut(styles, columns), used,
        complex: complex || source_complex, legacy_overwrite: true,
    };
    match row.copy(source, source_columns, source_styles, from as usize, to as usize, destination as usize) {
        Ok(bitmap) => row.used as i64 | ((row.complex as i64) << 32) | ((bitmap as i64) << 33),
        Err(error) => error,
    }
}

/// Read-only column lookup; storage is pinned only for this call.
#[no_mangle]
pub unsafe extern "C" fn zhiyu_row_lookup(
    text: *const u16, capacity: usize, used: usize, columns: usize, column: i32,
    wide: bool,
) -> i32 {
    if text.is_null() || used > capacity || columns > capacity || column < 0 { return -1; }
    let text = std::slice::from_raw_parts(text, capacity);
    if wide {
        wide_at(text, used, column as usize).map(|v| v as i32).unwrap_or(-4)
    } else {
        column_start(text, used, columns, column as usize).map(|v| v as i32).unwrap_or(-4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_wide_write_preserves_last_cell_and_its_neighbor() {
        for legacy_overwrite in [false, true] {
            let mut text = [32u16; 12];
            let mut styles = [0i64; 3];
            let mut row = Row { text: &mut text, styles: &mut styles, used: 3, complex: false, legacy_overwrite };
            row.set(2, 'X' as i32, 9).unwrap();
            assert_eq!(row.set(2, '中' as i32, 7), Err(-2));
            assert_eq!(&row.text[..row.used], &[32, 32, 88]);
            assert_eq!(&row.styles[..], &[0, 0, 9]);
            assert!(!row.complex);

            row.set(1, '枝' as i32, 4).unwrap();
            row.set(2, 0x308, 6).unwrap();
            assert_eq!(row.set(2, '😀' as i32, 8), Err(-2));
            assert_eq!(&row.text[..row.used], &[32, '枝' as u16, 0x308]);
            assert_eq!(&row.styles[..], &[0, 4, 6]);
        }
    }

    #[test]
    fn wide_and_combining_overwrite() {
        let mut text = [32u16; 48]; let mut styles = [0i64; 8];
        let mut row = Row { text: &mut text, styles: &mut styles, used: 8, complex: false, legacy_overwrite: false };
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
        let mut row = Row { text: &mut text, styles: &mut styles, used: 8, complex: false, legacy_overwrite: false };
        row.set(0, 0x1d11e, 0).unwrap();
        for _ in 0..100 { row.set(0, 0x308, 0).unwrap(); }
        assert_eq!(row.used, 24); assert_eq!(row.start(1), Ok(17));
        row.set(0, 65, 0).unwrap(); assert_eq!(row.used, 8);
    }
}
