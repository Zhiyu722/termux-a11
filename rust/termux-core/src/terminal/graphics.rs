//! iTerm image framing and SIXEL rasterization. Android only decodes image
//! formats it supports and places the bitmap on the canvas.
use super::{Event, Terminal};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};

pub(super) const LIMIT: usize = 128 * 1024 * 1024;
const MAX_PIXELS: usize = 25 * 1024 * 1024;
// Android Canvas/Bitmap rejects dimensions above this even when total area is small.
const MAX_BITMAP_DIMENSION: usize = 32_766;

pub(super) fn decode(data: &str) -> Option<Vec<u8>> {
    if data.len() > LIMIT { return None; }
    let mut compact;
    let input = if data.bytes().any(|b| b.is_ascii_whitespace()) {
        compact = Vec::new();
        compact.try_reserve_exact(data.len()).ok()?;
        compact.extend(data.bytes().filter(|b| !b.is_ascii_whitespace()));
        &compact[..]
    } else { data.as_bytes() };
    let engine = if input.ends_with(b"=") { &STANDARD } else { &STANDARD_NO_PAD };
    let mut decoded = Vec::new();
    decoded.try_reserve_exact(input.len().div_ceil(4) * 3).ok()?;
    engine.decode_vec(input, &mut decoded).ok()?;
    Some(decoded)
}

#[derive(Debug, PartialEq)]
pub struct Inline {
    pub width: i32, pub height: i32, pub preserve: bool, pub bytes: Vec<u8>,
}

pub(super) struct Transfer {
    width: i32, height: i32, preserve: bool, encoded: String,
}

fn dimension(spec: &str, cell: i32, count: usize) -> Option<i32> {
    let (value, factor, divisor) = if let Some(px) = spec.strip_suffix("px") { (px, 1, 1) }
        else if let Some(percent) = spec.strip_suffix('%') { (percent, cell as i64 * count as i64, 100) }
        else { (spec, cell as i64, 1) };
    let size = value.parse::<i64>().ok()?.checked_mul(factor)? / divisor;
    i32::try_from(size).ok().filter(|&v| v > 0)
}

impl Transfer {
    fn new(term: &Terminal, args: &str) -> Option<Self> {
        let (mut inline, mut preserve, mut width, mut height) = (false, true, -1, -1);
        for arg in args.split(';').filter(|s| !s.is_empty()) {
            let (key, value) = arg.trim().split_once('=')?;
            if key.eq_ignore_ascii_case("inline") { inline = value == "1"; }
            else if key.eq_ignore_ascii_case("preserveAspectRatio") { preserve = value != "0"; }
            else if key.eq_ignore_ascii_case("width") { width = dimension(value, term.cell_w, term.cols).unwrap_or(-1); }
            else if key.eq_ignore_ascii_case("height") { height = dimension(value, term.cell_h, term.rows).unwrap_or(-1); }
        }
        inline.then_some(Self { width, height, preserve, encoded: String::new() })
    }

    fn finish(&self, data: &str) -> Option<Inline> {
        let bytes = decode(data)?;
        (bytes.len() > 1).then_some(Inline { width: self.width, height: self.height, preserve: self.preserve, bytes })
    }
}

impl Terminal {
    pub(super) fn inline(&mut self, data: &str) {
        let previous = self.multipart.take();
        let image = if let Some(args) = data.strip_prefix("File=") {
            args.split_once(':').and_then(|(options, bytes)| Transfer::new(self, options)?.finish(bytes))
        } else if let Some(options) = data.strip_prefix("MultipartFile=") {
            self.multipart = Transfer::new(self, options);
            None
        } else if let Some(bytes) = data.strip_prefix("FilePart=") {
            if let Some(mut transfer) = previous {
                if transfer.encoded.len() + bytes.len() <= LIMIT && transfer.encoded.try_reserve(bytes.len()).is_ok() {
                    transfer.encoded.push_str(bytes);
                    self.multipart = Some(transfer);
                }
            }
            None
        } else if data == "FileEnd" {
            previous.and_then(|transfer| transfer.finish(&transfer.encoded))
        } else {
            if data.starts_with("ReportCellSize") {
                self.write(format!("\x1b]1337;ReportCellSize={};{}\x07", self.cell_h, self.cell_w));
            }
            None
        };
        if let Some(image) = image { self.events.push_back(Event::Image(image)); }
    }
}

#[derive(Debug, PartialEq)]
pub struct Raster {
    pub width: usize, pub height: usize, pub pixels: Vec<i32>,
}

fn number(input: &mut &[u8]) -> Option<usize> {
    let mut n = 0usize;
    let start = input.len();
    while let Some(digit @ b'0'..=b'9') = input.first().copied() {
        n = n.checked_mul(10)?.checked_add((digit - b'0') as usize)?;
        *input = &input[1..];
    }
    (input.len() < start).then_some(n)
}

fn extra(input: &mut &[u8]) -> Option<usize> {
    *input = input.strip_prefix(b";")?;
    number(input)
}

impl Raster {
    pub fn parse(data: &[u8]) -> Option<Self> {
        // Determine the true bounds, including repeated columns, before allocating.
        let (width, height) = Self::walk(data, None)?;
        let size = width.checked_mul(height)?;
        if size == 0 || size > MAX_PIXELS || width > MAX_BITMAP_DIMENSION || height > MAX_BITMAP_DIMENSION {
            return None;
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(size).ok()?;
        pixels.resize(size, 0);
        let mut canvas = Self { width, height, pixels };
        Self::walk(data, Some(&mut canvas))?;
        Some(canvas)
    }

    fn walk(mut input: &[u8], mut target: Option<&mut Self>) -> Option<(usize, usize)> {
        let (mut x, mut y, mut width, mut height) = (0usize, 0usize, 0, 0);
        let mut colors = [0u32; 256];
        colors[..16].copy_from_slice(&[
            0xff000000, 0xff3333cc, 0xffcc2323, 0xff33cc33, 0xffcc33cc, 0xff33cccc, 0xffcccc33, 0xff777777,
            0xff444444, 0xff565699, 0xff994444, 0xff569956, 0xff995699, 0xff569999, 0xff999956, 0xffcccccc,
        ]);
        let mut color = colors[0];
        let mut repeat = 1;
        // Constrain work even when the same line is repeatedly overprinted.
        let mut remaining = MAX_PIXELS * 2;
        while let Some((&ch, rest)) = input.split_first() {
            input = rest;
            match ch {
                b'?'..=b'~' => {
                    remaining = remaining.checked_sub(repeat)?;
                    let right = x + repeat;
                    width = width.max(right);
                    height = height.max(y + 6);
                    if width > MAX_BITMAP_DIMENSION || height > MAX_BITMAP_DIMENSION
                        || width.checked_mul(height)? > MAX_PIXELS { return None; }
                    if let Some(canvas) = target.as_deref_mut() {
                        let mask = ch - b'?';
                        for bit in 0..6 {
                            if mask & (1 << bit) == 0 { continue; }
                            let row = (y + bit) * canvas.width;
                            canvas.pixels.get_mut(row + x..row + right)?.fill(color as i32);
                        }
                    }
                    x = right;
                    repeat = 1;
                }
                b'$' => { x = 0; repeat = 1; }
                b'-' => { x = 0; y += 6; repeat = 1; }
                b'!' => {
                    repeat = number(&mut input)?.max(1);
                    if repeat > 8192 { return None; }
                }
                b'#' => {
                    let entry = colors.get_mut(number(&mut input)?)?;
                    if input.starts_with(b";") {
                        if extra(&mut input)? != 2 { return None; }
                        *entry = 0xff;
                        for _ in 0..3 {
                            let channel = extra(&mut input)?;
                            if channel > 100 { return None; }
                            *entry = (*entry << 8) | (channel as u32 * 255 / 100);
                        }
                    }
                    color = *entry;
                }
                b'"' => {
                    // Raster attributes are hints. The final cropped size follows actual data.
                    number(&mut input)?;
                    extra(&mut input)?;
                    let w = extra(&mut input)?;
                    let h = extra(&mut input)?;
                    if w.checked_mul(h)? > MAX_PIXELS { return None; }
                }
                b if b.is_ascii_whitespace() => () ,
                _ => return None,
            }
        }
        Some((width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sixel_color_overprint_and_repeat() {
        let image = Raster::parse(b"\"1;1;3;12#2;2;100;0;0!3~$#1;2;0;0;100@-#2B").unwrap();
        assert_eq!((image.width, image.height), (3, 12));
        assert_eq!(image.pixels[0] as u32, 0xff0000ff);
        assert_eq!(image.pixels[17] as u32, 0xffff0000);
        assert_eq!(image.pixels[21] as u32, 0xffff0000);
        assert_eq!(image.pixels[24], 0);
    }
    #[test]
    fn rejects_rasters_that_android_cannot_represent_as_bitmaps() {
        let wide = vec![b'~'; MAX_BITMAP_DIMENSION + 1];
        assert!(Raster::parse(&wide).is_none());

        let mut tall = vec![b'-'; MAX_BITMAP_DIMENSION / 6];
        tall.push(b'~');
        assert!(Raster::parse(&tall).is_none());
    }

    #[test]
    fn malformed_rasters_do_not_allocate_unbounded_images() {
        for bad in ["!8193~", "#256@", "#1;2;0;101;0~", "\"1;1;80000;90000~", "!99999999999999999999999999~", "#1;"] {
            assert!(Raster::parse(bad.as_bytes()).is_none());
        }
    }
}
