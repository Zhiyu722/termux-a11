//! JNI boundary for the terminal. Array lengths and identity are checked before
//! entering a critical region. Guards release pins on every return path.
use crate::{csi, pty, row, utf8, width};
use jni_sys::*;
mod buffer;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{null, null_mut};

#[derive(Clone, Copy)]
struct Env(*mut JNIEnv);

impl Env {
    unsafe fn len(self, array: jarray) -> usize {
        if array.is_null() { return 0; }
        ((**self.0).GetArrayLength.unwrap())(self.0, array) as usize
    }

    unsafe fn same(self, a: jobject, b: jobject) -> bool {
        ((**self.0).IsSameObject.unwrap())(self.0, a, b) != 0
    }

    unsafe fn throw(self, message: &CStr) -> jint {
        let jni = &**self.0;
        if (jni.ExceptionCheck.unwrap())(self.0) == 0 {
            let class = (jni.FindClass.unwrap())(self.0, c"java/lang/RuntimeException".as_ptr());
            if !class.is_null() {
                (jni.ThrowNew.unwrap())(self.0, class, message.as_ptr());
                (jni.DeleteLocalRef.unwrap())(self.0, class);
            }
        }
        -1
    }

    /// Read Java UTF-16 directly. JNI modified UTF-8 would split non-BMP path
    /// characters into surrogate encodings that execvp cannot resolve.
    unsafe fn string(self, value: jstring) -> Option<String> {
        if value.is_null() { return None; }
        let jni = &**self.0;
        let len = (jni.GetStringLength.unwrap())(self.0, value);
        let chars = (jni.GetStringChars.unwrap())(self.0, value, null_mut());
        if chars.is_null() { return None; }
        let string = String::from_utf16_lossy(std::slice::from_raw_parts(chars, len as usize));
        (jni.ReleaseStringChars.unwrap())(self.0, value, chars);
        Some(string)
    }

    unsafe fn c_string(self, value: jstring) -> Option<CString> {
        CString::new(self.string(value)?).ok()
    }

    unsafe fn strings(self, array: jobjectArray) -> Option<Vec<CString>> {
        let length = self.len(array);
        let mut strings = Vec::new();
        strings.try_reserve_exact(length).ok()?;
        for i in 0..length {
            let element = ((**self.0).GetObjectArrayElement.unwrap())(self.0, array, i as jint);
            if element.is_null() { return None; }
            let string = self.c_string(element);
            ((**self.0).DeleteLocalRef.unwrap())(self.0, element);
            strings.push(string?);
        }
        Some(strings)
    }

    // Only nested pin/release operations are allowed until all guards drop.
    unsafe fn pin(self, array: jarray, mode: jint) -> Option<Pin> {
        let data = ((**self.0).GetPrimitiveArrayCritical.unwrap())(self.0, array, null_mut());
        if data.is_null() { return None; }
        Some(Pin { env: self.0, array, data, mode })
    }
}

struct Pin {
    env: *mut JNIEnv,
    array: jarray,
    data: *mut c_void,
    mode: jint,
}

impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            ((**self.env).ReleasePrimitiveArrayCritical.unwrap())(
                self.env, self.array, self.data, self.mode,
            );
        }
    }
}

fn pointers(strings: &[CString]) -> Vec<*const c_char> {
    strings.iter().map(|s| s.as_ptr()).chain(std::iter::once(null())).collect()
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_createSubprocess(
    env: *mut JNIEnv, _: jclass, command: jstring, cwd: jstring, arguments: jobjectArray,
    environment: jobjectArray, process_id: jintArray, rows: jint, columns: jint,
    width: jint, height: jint,
) -> jint {
    let e = Env(env);
    if e.len(process_id) < 1 { return e.throw(c"Missing pid output"); }
    let Some(cmd) = e.c_string(command) else { return e.throw(c"Invalid subprocess command"); };
    let Some(dir) = e.c_string(cwd) else { return e.throw(c"Invalid working directory"); };
    let Some(mut args) = e.strings(arguments) else { return e.throw(c"Invalid subprocess arguments"); };
    let Some(vars) = e.strings(environment) else { return e.throw(c"Invalid environment"); };
    if args.is_empty() { args.push(cmd.clone()); }
    let argv = pointers(&args);
    let envp = pointers(&vars);
    let mut pid = 0;
    let fd = pty::zhiyu_create_subprocess(cmd.as_ptr(), dir.as_ptr(), argv.as_ptr(),
        envp.as_ptr(), &mut pid, rows, columns, width, height);
    if fd < 0 { return e.throw(c"Could not create the terminal subprocess"); }
    ((**env).SetIntArrayRegion.unwrap())(env, process_id, 0, 1, &pid);
    fd
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_setPtyWindowSize(
    _: *mut JNIEnv, _: jclass, fd: jint, rows: jint, columns: jint, width: jint, height: jint,
) {
    pty::zhiyu_set_pty_window_size(fd, rows, columns, width, height);
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_waitFor(
    _: *mut JNIEnv, _: jclass, pid: jint,
) -> jint {
    pty::zhiyu_wait_for(pid)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_close(
    _: *mut JNIEnv, _: jclass, fd: jint,
) {
    pty::zhiyu_close(fd);
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_wcWidth(
    _: *mut JNIEnv, _: jclass, point: jint,
) -> jint {
    width::zhiyu_wcwidth(point)
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_utf8Step(
    _: *mut JNIEnv, _: jclass, state: jint, input: jbyte,
) -> jlong {
    utf8::zhiyu_utf8_step(state as u32, input as u8) as jlong
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_rowSetChar(
    env: *mut JNIEnv, _: jclass, text: jcharArray, styles: jlongArray, used: jint,
    complex: jboolean, column: jint, point: jint, style: jlong,
) -> jlong {
    let e = Env(env);
    let (capacity, columns) = (e.len(text), e.len(styles));
    if capacity == 0 || columns == 0 || used < 0 { return -1; }
    let Some(chars) = e.pin(text, 0) else { return -4; };
    let Some(cells) = e.pin(styles, 0) else { return -4; };
    row::zhiyu_row_set_char(chars.data.cast(), capacity, cells.data.cast(), columns,
        used as usize, complex != 0, column, point, style)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_rowLookup(
    env: *mut JNIEnv, _: jclass, text: jcharArray, used: jint, columns: jint,
    column: jint, wide: jboolean,
) -> jint {
    let e = Env(env);
    let capacity = e.len(text);
    if text.is_null() || used < 0 || columns < 0 { return -1; }
    if columns == 0 && column == 0 { return 0; }
    let Some(chars) = e.pin(text, JNI_ABORT) else { return -4; };
    row::zhiyu_row_lookup(chars.data.cast(), capacity, used as usize, columns as usize,
        column, wide != 0)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_rowCopy(
    env: *mut JNIEnv, _: jclass, text: jcharArray, styles: jlongArray, used: jint,
    complex: jboolean, source: jcharArray, source_used: jint, source_columns: jint,
    source_styles: jlongArray, source_complex: jboolean, from: jint, to: jint, destination: jint,
) -> jlong {
    let e = Env(env);
    let (capacity, columns, size) = (e.len(text), e.len(styles), e.len(source));
    if capacity == 0 || columns == 0 || size == 0 || used < 0 || source_used < 0
        || source_columns < 0 || e.same(text, source)
        || (!source_styles.is_null() && (e.same(styles, source_styles)
            || e.len(source_styles) != source_columns as usize)) { return -1; }
    let Some(chars) = e.pin(text, 0) else { return -4; };
    let Some(cells) = e.pin(styles, 0) else { return -4; };
    let Some(input) = e.pin(source, JNI_ABORT) else { return -4; };
    let src_styles = if source_styles.is_null() { None } else {
        let Some(pin) = e.pin(source_styles, JNI_ABORT) else { return -4; };
        Some(pin)
    };
    let src_ptr = src_styles.as_ref().map_or(null(), |pin| pin.data.cast::<i64>() as *const i64);
    row::zhiyu_row_copy(chars.data.cast(), capacity, cells.data.cast(), columns, used as usize,
        complex != 0, input.data.cast(), size, source_used as usize, source_columns as usize,
        src_ptr, source_complex != 0, from, to, destination)
}

/// Bits 0..31 hold the subparameter mask, bits 32..36 the active slot.
/// Higher bits mark a full parameter list. Unknown tokens return -1.
#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_csiPush(
    env: *mut JNIEnv, _: jclass, args: jintArray, index: jint, sub: jint, input: jint,
) -> jlong {
    let e = Env(env);
    if e.len(args) != csi::MAX_ARGS { return -1; }
    let Some(pin) = e.pin(args, 0) else { return -1; };
    let values = std::slice::from_raw_parts_mut(pin.data.cast::<i32>(), csi::MAX_ARGS);
    let (mut slot, mut mask) = (index as usize, sub as u32);
    let status = match csi::push(values, &mut slot, &mut mask, input) {
        csi::Parse::Accepted => 0,
        csi::Parse::Full => 1i64 << 37,
        csi::Parse::Unknown => return -1,
    };
    status | ((slot as i64) << 32) | mask as i64
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_sgr(
    env: *mut JNIEnv, _: jclass, args: jintArray, count: jint, sub: jint, colors: jintArray,
) -> jint {
    let e = Env(env);
    if !(1..=csi::MAX_ARGS as i32).contains(&count) || e.len(args) < count as usize
        || e.len(colors) < 4 || e.same(args, colors) { return e.throw(c"Invalid SGR arrays"); }
    let jni = &**env;
    let mut params = [0; csi::MAX_ARGS];
    let mut state = [0; 4];
    (jni.GetIntArrayRegion.unwrap())(env, args, 0, count, params.as_mut_ptr());
    (jni.GetIntArrayRegion.unwrap())(env, colors, 0, 4, state.as_mut_ptr());
    let mut rendition = csi::Rendition {
        foreground: state[0], background: state[1], underline: state[2], effect: state[3],
    };
    let warning = rendition.apply(&params[..count as usize], sub as u32);
    state = [rendition.foreground, rendition.background, rendition.underline, rendition.effect];
    (jni.SetIntArrayRegion.unwrap())(env, colors, 0, 4, state.as_ptr());
    warning
}

impl Env {
    unsafe fn new_string(self, text: &str) -> jstring {
        // NewStringUTF would truncate Ctrl+Space (a literal NUL).
        let units: Vec<u16> = text.encode_utf16().collect();
        ((**self.0).NewString.unwrap())(self.0, units.as_ptr(), units.len() as jint)
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_keyCode(
    env: *mut JNIEnv, _: jclass, code: jint, mode: jint, cursor: jboolean, keypad: jboolean,
) -> jstring {
    let Some(sequence) = crate::keys::key(code, mode as u32, cursor != 0, keypad != 0) else {
        return null_mut();
    };
    Env(env).new_string(&sequence)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_termcap(
    env: *mut JNIEnv, _: jclass, cap: jstring, cursor: jboolean, keypad: jboolean,
) -> jstring {
    let e = Env(env);
    let Some(name) = e.string(cap) else { return null_mut(); };
    let Some(sequence) = crate::keys::termcap(&name, cursor != 0, keypad != 0) else {
        return null_mut();
    };
    e.new_string(&sequence)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_encodeInput(
    env: *mut JNIEnv, _: jclass, escape: jboolean, point: jint, output: jbyteArray,
) -> jint {
    let Some(ch) = char::from_u32(point as u32) else { return -1; };
    let mut bytes = [0x1b; 5];
    let offset = usize::from(escape != 0);
    let len = offset + ch.encode_utf8(&mut bytes[offset..]).len();
    if Env(env).len(output) < len { return -1; }
    ((**env).SetByteArrayRegion.unwrap())(env, output, 0, len as jint, bytes.as_ptr().cast());
    len as jint
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_decodeUtf8(
    env: *mut JNIEnv, _: jclass, state: jint, input: jbyteArray, offset: jint,
    count: jint, output: jintArray,
) -> jlong {
    let e = Env(env);
    let out_len = e.len(output);
    if offset < 0 || !(1..=4096).contains(&count) || e.len(input) < offset as usize + count as usize
        || out_len <= count as usize { return -1; }
    let Some(source) = e.pin(input, JNI_ABORT) else { return -1; };
    let Some(target) = e.pin(output, 0) else { return -1; };
    let bytes = std::slice::from_raw_parts(source.data.cast::<u8>().add(offset as usize), count as usize);
    let events = std::slice::from_raw_parts_mut(target.data.cast::<i32>(), out_len);
    match utf8::decode_into(state as u32, bytes, events) {
        Some((next, len)) => ((len as i64) << 32) | next as i64,
        None => -1,
    }
}

impl Env {
    unsafe fn byte_array(self, bytes: &[u8]) -> jbyteArray {
        if bytes.is_empty() { return null_mut(); }
        let Ok(length) = jint::try_from(bytes.len()) else {
            self.throw(c"Input is too long");
            return null_mut();
        };
        let array = ((**self.0).NewByteArray.unwrap())(self.0, length);
        if !array.is_null() {
            ((**self.0).SetByteArrayRegion.unwrap())(self.0, array, 0, length, bytes.as_ptr().cast());
        }
        array
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_paste(
    env: *mut JNIEnv, _: jclass, input: jstring, bracketed: jboolean,
) -> jbyteArray {
    let e = Env(env);
    let Some(text) = e.string(input) else { return null_mut(); };
    e.byte_array(&crate::keys::paste(&text, bracketed != 0))
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_mouse(
    env: *mut JNIEnv, _: jclass, button: jint, column: jint, row: jint, pressed: jboolean,
    columns: jint, rows: jint, motion: jboolean, sgr: jboolean,
) -> jbyteArray {
    let Some(bytes) = crate::keys::mouse(button, column, row, pressed != 0, columns, rows,
        motion != 0, sgr != 0) else { return null_mut(); };
    Env(env).byte_array(&bytes)
}
