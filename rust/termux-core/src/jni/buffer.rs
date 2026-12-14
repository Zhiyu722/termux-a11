//! The registry stores checked IDs, never pointers in Java longs. A screen can
//! be released while another thread holds a snapshot without invalidating it.
use super::*;
use crate::screen::{Screen, NORMAL};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicI64, Ordering};

type Screens = HashMap<i64, Arc<Mutex<Screen>>>;
static SCREENS: OnceLock<Mutex<Screens>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn registry() -> &'static Mutex<Screens> { SCREENS.get_or_init(Default::default) }

pub(super) fn screen(id: i64) -> Option<Arc<Mutex<Screen>>> {
    registry().lock().ok()?.get(&id).cloned()
}

fn access<T>(id: i64, default: T, f: impl FnOnce(&mut Screen) -> T) -> T {
    let Some(owner) = screen(id) else { return default; };
    let Ok(mut screen) = owner.lock() else { return default; };
    f(&mut screen)
}

pub(super) fn dimensions(cols: i32, rows: i32, limit: i32) -> bool {
    cols > 0 && rows > 0 && limit > 0 && limit <= 100_000 && rows <= 100_000
        && cols <= 65535 && i64::from(rows) * i64::from(cols) <= 16_777_216
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenNew(
    _: *mut JNIEnv, _: jclass, cols: jint, rows: jint, limit: jint,
) -> jlong {
    if !dimensions(cols, rows, limit) { return 0; }
    let value = Screen::new(cols as usize, rows as usize, limit as usize, NORMAL);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let Ok(mut map) = registry().lock() else { return 0; };
    map.insert(id, Arc::new(Mutex::new(value)));
    id
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenDrop(_: *mut JNIEnv, _: jclass, id: jlong) {
    let screen = registry().lock().ok().and_then(|mut map| map.remove(&id));
    drop(screen);
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenHistory(
    _: *mut JNIEnv, _: jclass, id: jlong, clear: jboolean,
) -> jint {
    access(id, -1, |s| {
        if clear != 0 { s.clear_history(); }
        s.history() as jint
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_screenLine(
    env: *mut JNIEnv, _: jclass, id: jlong, y: jint, chars: jcharArray, styles: jlongArray,
    widths: jbyteArray,
) -> jlong {
    let e = Env(env);
    let (capacity, columns) = (e.len(chars), e.len(styles));
    access(id, 0, |s| {
        let Some(line) = s.line(y) else { return 0; };
        if columns != line.styles.len() { return 0; }
        let len = line.text.len();
        if capacity < len || (line.complex && e.len(widths) < len) { return -(len as jlong); }
        // Most lines are one cell per UTF-16 unit. For the others, calculate
        // each scalar's width once, in the same snapshot as the glyphs.
        if line.complex {
            let Some(pin) = e.pin(widths, 0) else { return 0; };
            let out = std::slice::from_raw_parts_mut(pin.data.cast::<jbyte>(), len);
            let mut i = 0;
            while i < len {
                let Ok((point, units)) = row::point(&line.text, i) else { return 0; };
                out[i] = if (32..=126).contains(&point) { 1 } else {
                    width::zhiyu_wcwidth(point) as jbyte
                };
                if units == 2 { out[i + 1] = 0; }
                i += units;
            }
        }
        let jni = &**env;
        (jni.SetCharArrayRegion.unwrap())(env, chars, 0, len as jint, line.text.as_ptr());
        (jni.SetLongArrayRegion.unwrap())(env, styles, 0, columns as jint, line.styles.as_ptr());
        len as jlong | ((line.complex as jlong) << 32) | ((line.bitmap as jlong) << 33)
            | ((line.wrapped as jlong) << 34)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenWrap(
    _: *mut JNIEnv, _: jclass, id: jlong, y: jint, set: jint,
) -> jboolean {
    access(id, 0, |s| {
        let Some(line) = s.line_mut(y) else { return 0; };
        if set >= 0 { line.wrapped = set != 0; }
        line.wrapped as jboolean
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenStyle(
    _: *mut JNIEnv, _: jclass, id: jlong, y: jint, x: jint,
) -> jlong {
    access(id, NORMAL, |s| s.line(y).and_then(|line| line.styles.get(x as usize)).copied().unwrap_or(NORMAL))
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenSet(
    _: *mut JNIEnv, _: jclass, id: jlong, x: jint, y: jint, ch: jint, style: jlong,
) -> jboolean {
    access(id, false, |s| y >= 0 && s.line_mut(y).is_some_and(|line| line.set(x as usize, ch, style))) as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenFill(
    _: *mut JNIEnv, _: jclass, id: jlong, x: jint, y: jint, w: jint, h: jint, ch: jint, style: jlong,
) -> jboolean {
    access(id, false, |s| s.fill(x as usize, y as usize, w as usize, h as usize, ch, style)) as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenCopy(
    _: *mut JNIEnv, _: jclass, id: jlong, x: jint, y: jint, w: jint, h: jint, dx: jint, dy: jint,
) -> jboolean {
    access(id, false, |s| s.copy(x as usize, y as usize, w as usize, h as usize,
        dx as usize, dy as usize)) as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenScroll(
    _: *mut JNIEnv, _: jclass, id: jlong, top: jint, bottom: jint, style: jlong,
) -> jboolean {
    access(id, false, |s| s.scroll(top as usize, bottom as usize, style)) as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenEffects(
    _: *mut JNIEnv, _: jclass, id: jlong, bits: jint, enable: jboolean, reverse: jboolean,
    rectangular: jboolean, lm: jint, rm: jint, top: jint, left: jint, bottom: jint, right: jint,
) {
    access(id, (), |s| s.effects(bits, enable != 0, reverse != 0, rectangular != 0,
        lm, rm, top, left, bottom, right));
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_screenText(
    env: *mut JNIEnv, _: jclass, id: jlong, x1: jint, y1: jint, x2: jint, y2: jint,
    join: jboolean, full: jboolean, word: jboolean,
) -> jstring {
    let units = access(id, Vec::new(), |s| if word != 0 { s.word(x1, y1) }
        else { s.selected(x1, y1, x2, y2, join != 0, full != 0) });
    let Ok(len) = i32::try_from(units.len()) else {
        Env(env).throw(c"Selection is too long");
        return null_mut();
    };
    ((**env).NewString.unwrap())(env, units.as_ptr(), len)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_screenBitmaps(
    env: *mut JNIEnv, _: jclass, id: jlong,
) -> jintArray {
    let ids = access(id, Vec::new(), |s| s.bitmaps().into_iter().collect::<Vec<jint>>());
    let array = ((**env).NewIntArray.unwrap())(env, ids.len() as jint);
    if !array.is_null() && !ids.is_empty() {
        ((**env).SetIntArrayRegion.unwrap())(env, array, 0, ids.len() as jint, ids.as_ptr());
    }
    array
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_screenResize(
    _: *mut JNIEnv, _: jclass, id: jlong, cols: jint, rows: jint, limit: jint, x: jint, y: jint,
    style: jlong, alt: jboolean,
) -> jlong {
    if !dimensions(cols, rows, limit) || cols < 2 || x < 0 || y < 0 { return -1; }
    access(id, -1, |s| {
        let cursor = s.resize(cols as usize, rows as usize, limit as usize,
            (x as usize, y as usize), style, alt != 0);
        ((cursor.1 as i64) << 32) | cursor.0 as i64
    })
}
