//! Incremental UTF-8 decoder. A packed value carries state without native heap
//! ownership. Events preserve the emulator's distinction between emitting a
//! replacement glyph and processing a codepoint inside an escape sequence.
const REPLACEMENT: u32 = 0xfffd;
const EMIT_REPLACEMENT: u64 = 1 << 55;
fn event(point: u32, kind: u64) -> u64 { ((point as u64) << 32) | (kind << 53) }
fn initial(byte: u8) -> u64 {
    if byte < 0x80 { return event(byte as u32, 1); }
    let (remaining, length, mask) = match byte {
        0xc0..=0xdf => (1, 2, 0x1f),
        0xe0..=0xef => (2, 3, 0x0f),
        0xf0..=0xf7 => (3, 4, 0x07),
        _ => return event(REPLACEMENT, 1),
    };
    (byte as u64 & mask) | (remaining << 24) | (length << 26)
}
/// State uses bits 0..20 for payload, 24..25 for continuation count and
/// 26..28 for sequence length. Result adds a codepoint and event tags.
#[no_mangle]
pub extern "C" fn zhiyu_utf8_step(state: u32, byte: u8) -> u64 {
    let remaining = (state >> 24) & 3;
    if remaining == 0 { return initial(byte); }
    if byte & 0xc0 != 0x80 { return EMIT_REPLACEMENT | initial(byte); }
    let length = (state >> 26) & 7;
    let point = ((state & 0x1fffff) << 6) | (byte as u32 & 0x3f);
    if remaining > 1 {
        return (point | ((remaining - 1) << 24) | (length << 26)) as u64;
    }
    // Match the original decoder's exact overlong boundaries.
    let point = if (point <= 0x7f && length > 1)
        || (point < 0x7ff && length > 2) || (point < 0xffff && length > 3) {
        REPLACEMENT
    } else { point };
    if (0x80..=0x9f).contains(&point) { 0 } else { event(point, 2) }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn decode(bytes: &[u8]) -> Vec<(u32, u64)> {
        let mut state = 0;
        let mut output = Vec::new();
        for &byte in bytes {
            let result = zhiyu_utf8_step(state, byte);
            state = result as u32;
            if result & EMIT_REPLACEMENT != 0 { output.push((REPLACEMENT, 3)); }
            let kind = (result >> 53) & 3;
            if kind != 0 { output.push((((result >> 32) & 0x1fffff) as u32, kind)); }
        }
        output
    }
    #[test]
    fn chinese_emoji_and_ascii() {
        assert_eq!(decode("中😀A".as_bytes()), vec![(0x4e2d,2),(0x1f600,2),(65,1)]);
    }
    #[test]
    fn invalid_sequence_preserves_successor() {
        assert_eq!(decode(&[0xe4,0xb8,27,65]), vec![(REPLACEMENT,3),(27,1),(65,1)]);
        assert_eq!(decode(&[0xc0,0xaf,0x80]), vec![(REPLACEMENT,2),(REPLACEMENT,1)]);
        assert!(decode(&[0xc2,0x9b]).is_empty());
    }
    #[test]
    fn state_can_reset_mid_sequence() {
        let pending = zhiyu_utf8_step(0,0xe4) as u32;
        assert_ne!(pending, 0);
        assert_eq!(zhiyu_utf8_step(0,65), event(65,1));
        let pending = zhiyu_utf8_step(pending,0xb8) as u32;
        assert_eq!(zhiyu_utf8_step(pending,0xad), event(0x4e2d,2));
    }
}

/// Each input byte can finish at most one new event. A pending sequence from
/// an earlier chunk may additionally emit a replacement before the first byte.
/// -1 denotes an explicitly emitted replacement. Bit 21 requests the platform
/// Unicode category check for a completed multibyte sequence.
pub fn decode_into(mut state: u32, bytes: &[u8], out: &mut [i32]) -> Option<(u32, usize)> {
    if out.len() <= bytes.len() { return None; }
    let mut count = 0;
    for &byte in bytes {
        let event = zhiyu_utf8_step(state, byte);
        state = event as u32;
        if event & EMIT_REPLACEMENT != 0 {
            out[count] = -1;
            count += 1;
        }
        let kind = (event >> 53) & 3;
        if kind != 0 {
            let point = ((event >> 32) & 0x1fffff) as i32;
            out[count] = if kind == 2 { point | (1 << 21) } else { point };
            count += 1;
        }
    }
    Some((state, count))
}
