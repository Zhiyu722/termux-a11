//! JNI owns handles to two screens and a VT parser per terminal. Engine locks
//! precede screen locks, and events are delivered only after all are released.
use super::*;
use crate::screen::Screen;
use crate::terminal::{colors, Event, Screens, Terminal};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

struct Engine {
    terminal: Mutex<Terminal>,
    main: Arc<Mutex<Screen>>,
    alt: Arc<Mutex<Screen>>,
}

type Registry = Mutex<HashMap<i64, Arc<Engine>>>;
static ENGINES: OnceLock<Registry> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn registry() -> &'static Registry { ENGINES.get_or_init(Default::default) }
fn engine(id: i64) -> Option<Arc<Engine>> { registry().lock().ok()?.get(&id).cloned() }

fn access<T>(id: i64, f: impl FnOnce(&mut Terminal, &mut Screens) -> T) -> Option<T> {
    let engine = engine(id)?;
    let mut t = engine.terminal.lock().ok()?;
    // Even two clients supplied the same pair of screens lock them in ID order.
    let mut main = engine.main.lock().ok()?;
    let mut alt = engine.alt.lock().ok()?;
    if main.cols == 0 || alt.cols == 0 { return None; }
    let active = if t.active == 0 { &*main } else { &*alt };
    if (active.cols, active.rows) != (t.cols, t.rows) { return None; }
    Some(f(&mut t, &mut [&mut main, &mut alt]))
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineNew(
    _: *mut JNIEnv, _: jclass, primary: jlong, secondary: jlong, width: jint, height: jint,
) -> jlong {
    if primary >= secondary { return 0; }
    let (Some(main), Some(alt)) = (buffer::screen(primary), buffer::screen(secondary)) else { return 0; };
    let terminal = {
        let (Ok(m), Ok(a)) = (main.lock(), alt.lock()) else { return 0; };
        if (m.cols, m.rows) != (a.cols, a.rows) { return 0; }
        Mutex::new(Terminal::new(m.cols, m.rows, width, height))
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let Ok(mut map) = registry().lock() else { return 0; };
    map.insert(id, Arc::new(Engine { terminal, main, alt }));
    id
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineDrop(_: *mut JNIEnv, _: jclass, id: jlong) {
    let old = registry().lock().ok().and_then(|mut map| map.remove(&id));
    drop(old);
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineResize(
    _: *mut JNIEnv, _: jclass, id: jlong, cols: jint, rows: jint, w: jint, h: jint,
) -> jboolean {
    if !buffer::dimensions(cols, rows, rows) { return 0; }
    access(id, |t, s| t.resize(s, cols as usize, rows as usize, w, h)).is_some() as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineForeground(
    _: *mut JNIEnv, _: jclass, id: jlong, pty: jlong, shell: jint,
) -> jint {
    let Some(group) = transport::session(pty).and_then(|s| s.foreground_group()) else { return -1; };
    access(id, |t, _| t.foreground(group, shell)).unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineReset(_: *mut JNIEnv, _: jclass, id: jlong) {
    access(id, |t, _| t.reset());
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineDec(
    _: *mut JNIEnv, _: jclass, id: jlong, setting: jboolean, external: jint,
) {
    access(id, |t, s| t.dec(s, setting != 0, external));
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_engineImage(
    _: *mut JNIEnv, _: jclass, id: jlong, lines: jint, column: jint,
) {
    access(id, |t, s| t.image_advance(s, lines, column));
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_engineProcess(
    env: *mut JNIEnv, _: jclass, id: jlong, input: jintArray, from: jint, count: jint, snapshot: jintArray,
) -> jint {
    let e = Env(env);
    let jni = &**env;
    if from < 0 || !(0..=4097).contains(&count) || e.len(input) < from as usize + count as usize
        || e.len(snapshot) != 17 || e.same(input, snapshot) { return -1; }
    let mut points = [0; 4097];
    if count > 0 { (jni.GetIntArrayRegion.unwrap())(env, input, from, count, points.as_mut_ptr()); }
    let Some((consumed, state)) = access(id, |t, s| {
        let mut n = 0;
        // Yield at host side effects so a bitmap, bell or title is seen in order.
        while n < count && t.events.is_empty() {
            t.process(s, points[n as usize]);
            n += 1;
        }
        let state = [t.x as i32, t.y as i32, t.active as i32, t.flags, t.shape,
            t.attrs.foreground, t.attrs.background, t.attrs.underline, t.attrs.effect, t.scrolled,
            s[0].cols as i32, s[0].rows as i32, s[0].limit as i32,
            s[1].cols as i32, s[1].rows as i32, s[1].limit as i32, t.events.len() as i32];
        t.scrolled = 0;
        t.shape = -1;
        (n, state)
    }) else { return -1; };
    (jni.SetIntArrayRegion.unwrap())(env, snapshot, 0, state.len() as jint, state.as_ptr());
    consumed
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_parseColor(
    env: *mut JNIEnv, _: jclass, spec: jstring,
) -> jint {
    Env(env).string(spec).and_then(|s| colors::parse(&s)).unwrap_or(0)
}

/// Returns a String, an ARGB int array, an encoded image byte array or null.
/// meta contains the event kind and up to three scalar arguments.
#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_engineEvent(
    env: *mut JNIEnv, _: jclass, id: jlong, meta: jintArray, palette: jintArray, defaults: jintArray,
) -> jobject {
    let e = Env(env);
    let jni = &**env;
    if e.len(meta) != 4 || e.len(palette) != colors::COUNT || e.len(defaults) != colors::COUNT {
        e.throw(c"Invalid event buffers");
        return null_mut();
    }
    let event = engine(id).and_then(|engine| engine.terminal.lock().ok()?.events.pop_front());
    let mut args = [0; 4];
    let mut data = null_mut();
    match event {
        Some(Event::Write(value)) => { args[0] = 1; data = e.new_string(&value); }
        Some(Event::Bell) => args[0] = 2,
        Some(Event::Cursor(enabled)) => args = [3, enabled as jint, 0, 0],
        Some(Event::Reset) => args[0] = 4,
        Some(Event::Title(title)) => {
            args[0] = 5;
            if let Some(value) = title { data = e.new_string(&value); }
        }
        Some(Event::Clipboard(text)) => { args[0] = 6; data = e.new_string(&text); }
        Some(Event::ClearHistory) => args[0] = 7,
        Some(Event::Palette(operations)) => {
            let (mut colors, mut theme) = ([0; colors::COUNT], [0; colors::COUNT]);
            let size = colors::COUNT as jint;
            (jni.GetIntArrayRegion.unwrap())(env, palette, 0, size, colors.as_mut_ptr());
            (jni.GetIntArrayRegion.unwrap())(env, defaults, 0, size, theme.as_mut_ptr());
            let (changed, reply) = colors::apply(&operations, &mut colors, &theme);
            if changed { (jni.SetIntArrayRegion.unwrap())(env, palette, 0, size, colors.as_ptr()); }
            if !reply.is_empty() { data = e.new_string(&reply); }
            args = [8, changed as jint, 0, 0];
        }
        Some(Event::Sixel(image)) => {
            args = [9, image.width as jint, image.height as jint, 0];
            let len = image.pixels.len() as jint;
            data = (jni.NewIntArray.unwrap())(env, len);
            if !data.is_null() { (jni.SetIntArrayRegion.unwrap())(env, data, 0, len, image.pixels.as_ptr()); }
        }
        Some(Event::Image(image)) => {
            args = [10, image.width, image.height, image.preserve as jint];
            data = e.byte_array(&image.bytes);
        }
        None => ()
    }
    if (jni.ExceptionCheck.unwrap())(env) == 0 {
        (jni.SetIntArrayRegion.unwrap())(env, meta, 0, 4, args.as_ptr());
    }
    data
}
