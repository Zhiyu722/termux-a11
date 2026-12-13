//! OSC and theme colors use identical X11 component scaling.
use std::fmt::Write;

pub const COUNT: usize = 259;
#[derive(Debug, PartialEq)]
pub enum Op {
    Set(usize, i32), Reset(usize), All, Query(usize, bool),
}

pub fn parse(value: &str) -> Option<i32> {
    if !value.is_ascii() { return None; }
    let parts = if let Some(hex) = value.strip_prefix('#') {
        if hex.len() % 3 != 0 { return None; }
        let n = hex.len() / 3;
        [&hex[..n], &hex[n..2*n], &hex[2*n..]]
    } else {
        let mut iter = value.strip_prefix("rgb:")?.split('/');
        let parts = [iter.next()?, iter.next()?, iter.next()?];
        if iter.next().is_some() { return None; }
        parts
    };
    let mut color = 0xff_u32;
    for part in parts {
        if !(1..=4).contains(&part.len()) || !part.as_bytes().iter().all(u8::is_ascii_hexdigit) { return None; }
        let v = u32::from_str_radix(part, 16).ok()?;
        color = color << 8 | v * 255 / ((1 << (4 * part.len())) - 1);
    }
    Some(color as i32)
}

pub fn operations(code: u16, data: &str, bell: bool) -> Vec<Op> {
    let mut result = vec![];
    let mut fields = data.split(';');
    let mut update = |i, spec: &str| {
        if spec == "?" { result.push(Op::Query(i, bell)); }
        else if let Some(rgb) = parse(spec) { result.push(Op::Set(i, rgb)); }
    };
    match code {
        4 => while let (Some(index), Some(spec)) = (fields.next(), fields.next()) {
            if let Ok(index) = index.parse::<u8>() { update(index as usize, spec); }
        },
        10..=12 => for (index, spec) in (code as usize + 246..COUNT).zip(fields) { update(index, spec); },
        104 if data.is_empty() => result.push(Op::All),
        104 => for index in fields.filter_map(|s| s.parse::<u8>().ok()) { result.push(Op::Reset(index as usize)); },
        110..=112 => result.push(Op::Reset(code as usize + 146)),
        _ => ()
    }
    result
}

/// Apply a whole OSC to the current Android theme. Queries see preceding changes.
pub fn apply(ops: &[Op], current: &mut [i32; COUNT], theme: &[i32; COUNT]) -> (bool, String) {
    let mut changed = false;
    let mut response = String::new();
    for op in ops {
        match *op {
            Op::Set(i, rgb) => current[i] = rgb,
            Op::Reset(i) => current[i] = theme[i],
            Op::All => *current = *theme,
            Op::Query(i, bell) => {
                if i < 256 { let _ = write!(response, "\x1b]4;{i}"); }
                else { let _ = write!(response, "\x1b]{}", i - 246); }
                let rgb = current[i];
                let component = |shift: i32| ((rgb >> shift) & 255) * 257;
                let _ = write!(response, ";rgb:{:04x}/{:04x}/{:04x}", component(16), component(8), component(0));
                response.push_str(if bell { "\x07" } else { "\x1b\\" });
                continue;
            }
        }
        changed = true;
    }
    (changed, response)
}
