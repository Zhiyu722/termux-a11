//! CSI parameter parsing and Select Graphic Rendition (SGR).
//! Numeric fields and colon-separated subparameters share 32 slots.

pub const MAX_ARGS: usize = 32;
pub const FOREGROUND: i32 = 256;
pub const BACKGROUND: i32 = 257;
pub const COLORS: i32 = 259;

pub const BOLD: i32 = 1;
pub const ITALIC: i32 = 1 << 1;
pub const UNDERLINE: i32 = 1 << 2;
pub const BLINK: i32 = 1 << 3;
pub const INVERSE: i32 = 1 << 4;
pub const INVISIBLE: i32 = 1 << 5;
pub const STRIKE: i32 = 1 << 6;
pub const DIM: i32 = 1 << 8;

#[derive(Debug, PartialEq)]
pub enum Parse {
    Accepted,
    Full,
    Unknown,
}

pub fn push(args: &mut [i32], index: &mut usize, sub: &mut u32, b: i32) -> Parse {
    if *index >= args.len() || *index >= MAX_ARGS {
        return Parse::Unknown;
    }
    match b {
        48..=57 => {
            let old = args[*index].clamp(0, 9999);
            args[*index] = (old * 10 + b - 48).min(9999);
        }
        58 | 59 => {
            if *index + 1 >= args.len().min(MAX_ARGS) {
                return Parse::Full;
            }
            *index += 1;
            if b == 58 {
                *sub |= 1 << *index;
            }
        }
        _ => return Parse::Unknown,
    }
    Parse::Accepted
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Rendition {
    pub foreground: i32,
    pub background: i32,
    pub underline: i32,
    pub effect: i32,
}

impl Default for Rendition {
    fn default() -> Self {
        Self { foreground: FOREGROUND, background: BACKGROUND, underline: 0, effect: 0 }
    }
}

impl Rendition {
    /// Returns the first incomplete RGB selector for an optional warning.
    pub fn apply(&mut self, args: &[i32], sub: u32) -> i32 {
        let mut warning = 0;
        let mut i = 0;
        while i < args.len().min(MAX_ARGS) {
            let parameter = args[i].max(0);
            let skip = sub & (1 << i) != 0;
            i += 1;
            if skip { continue; }
            match parameter {
                0 => {
                    self.foreground = FOREGROUND;
                    self.background = BACKGROUND;
                    self.effect = 0;
                }
                1 => self.effect |= BOLD,
                2 => self.effect |= DIM,
                3 => self.effect |= ITALIC,
                4 => {
                    let enabled = if i < args.len() && i < MAX_ARGS && sub & (1 << i) != 0 {
                        i += 1;
                        args[i - 1] != 0
                    } else { true };
                    if enabled { self.effect |= UNDERLINE; } else { self.effect &= !UNDERLINE; }
                }
                5 => self.effect |= BLINK,
                7 => self.effect |= INVERSE,
                8 => self.effect |= INVISIBLE,
                9 => self.effect |= STRIKE,
                22 => self.effect &= !(BOLD | DIM),
                23 => self.effect &= !ITALIC,
                24 => self.effect &= !UNDERLINE,
                25 => self.effect &= !BLINK,
                27 => self.effect &= !INVERSE,
                28 => self.effect &= !INVISIBLE,
                29 => self.effect &= !STRIKE,
                30..=37 => self.foreground = parameter - 30,
                38 | 48 | 58 => {
                    let color = match args[i..] {
                        [2, r, g, b, ..] => {
                            i += 4;
                            let (r, g, b) = (r.max(0), g.max(0), b.max(0));
                            if r > 255 || g > 255 || b > 255 { continue; }
                            (0xff00_0000u32 as i32) | (r << 16) | (g << 8) | b
                        }
                        [5, index, ..] => {
                            i += 2;
                            if index >= COLORS { continue; }
                            index.max(0)
                        }
                        [2, _, ..] => {
                            if warning == 0 { warning = parameter; }
                            continue;
                        }
                        _ => continue,
                    };
                    match parameter {
                        38 => self.foreground = color,
                        48 => self.background = color,
                        _ => self.underline = color,
                    }
                }
                39 => self.foreground = FOREGROUND,
                40..=47 => self.background = parameter - 40,
                49 => self.background = BACKGROUND,
                59 => self.underline = FOREGROUND,
                90..=97 => self.foreground = parameter - 90 + 8,
                100..=107 => self.background = parameter - 100 + 8,
                _ => {}
            }
        }
        warning
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_and_last_subparameter() {
        let mut values = [-1; MAX_ARGS];
        let (mut slot, mut mask) = (0, 0);
        for byte in b"123456789" {
            assert_eq!(push(&mut values, &mut slot, &mut mask, *byte as i32), Parse::Accepted);
        }
        assert_eq!(values[0], 9999);
        for _ in 0..30 { push(&mut values, &mut slot, &mut mask, 59); }
        assert_eq!(push(&mut values, &mut slot, &mut mask, 58), Parse::Accepted);
        assert_eq!(mask, 1 << 31);
        assert_eq!(push(&mut values, &mut slot, &mut mask, 59), Parse::Full);
        assert_eq!(slot, 31);
        assert_eq!(push(&mut values, &mut slot, &mut mask, 65), Parse::Unknown);
    }

    #[test]
    fn colors_and_underline() {
        let mut attrs = Rendition::default();
        attrs.apply(&[4, 2, 38, 2, 12, 34, 56, 48, 5, 258, 58, 5, 2], 2);
        assert_eq!(attrs.effect, UNDERLINE);
        assert_eq!(attrs.foreground as u32, 0xff0c2238);
        assert_eq!(attrs.background, 258);
        assert_eq!(attrs.underline, 2);
        attrs.apply(&[4, 0, 38, 5, 259], 2);
        assert_eq!(attrs.effect, 0);
        assert_eq!(attrs.foreground as u32, 0xff0c2238);
        assert_eq!(attrs.apply(&[38, 2, 255], 0), 38);
        attrs.apply(&[-1], 0);
        assert_eq!(attrs.foreground, FOREGROUND);
        assert_eq!(attrs.background, BACKGROUND);
    }
}
