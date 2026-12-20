//! JNI boundary for the terminal. Array lengths and identity are checked before
//! entering a critical region. Guards release pins on every return path.
use crate::{pty, row, transport, utf8, width};
use std::os::fd::{FromRawFd, OwnedFd};
use jni_sys::*;
mod buffer;
mod engine;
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
) -> jlong {
    let e = Env(env);
    if e.len(process_id) < 1 { return e.throw(c"Missing pid output") as jlong; }
    let Some(cmd) = e.c_string(command) else { return e.throw(c"Invalid subprocess command") as jlong; };
    let Some(dir) = e.c_string(cwd) else { return e.throw(c"Invalid working directory") as jlong; };
    let Some(mut args) = e.strings(arguments) else { return e.throw(c"Invalid subprocess arguments") as jlong; };
    let Some(vars) = e.strings(environment) else { return e.throw(c"Invalid environment") as jlong; };
    if args.is_empty() { args.push(cmd.clone()); }
    let argv = pointers(&args);
    let envp = pointers(&vars);
    let Ok(wake) = transport::wake_fd() else { return e.throw(c"Could not create a PTY event") as jlong; };
    let mut pid = 0;
    let fd = pty::spawn(cmd.as_ptr(), dir.as_ptr(), argv.as_ptr(),
        envp.as_ptr(), &mut pid, rows, columns, width, height, libc::O_NONBLOCK);
    if fd < 0 { return e.throw(c"Could not create the terminal subprocess") as jlong; }
    ((**env).SetIntArrayRegion.unwrap())(env, process_id, 0, 1, &pid);
    transport::register(OwnedFd::from_raw_fd(fd), wake)
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_setPtyWindowSize(
    _: *mut JNIEnv, _: jclass, id: jlong, rows: jint, columns: jint, width: jint, height: jint,
) {
    if let Some(s) = transport::session(id) { s.resize(rows, columns, width, height); }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_ptyRead(
    env: *mut JNIEnv, _: jclass, id: jlong, output: jbyteArray,
) -> jint {
    let Some(s) = transport::session(id) else { return -1; };
    let mut buf = [0u8; 4096];
    let len = Env(env).len(output).min(buf.len());
    // Blocking poll must never pin the VM's array.
    let Ok(n) = s.read(&mut buf[..len]) else { return -1; };
    if n == 0 { return -1; }
    ((**env).SetByteArrayRegion.unwrap())(env, output, 0, n as jint, buf.as_ptr().cast());
    n as jint
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_ptyWrite(
    env: *mut JNIEnv, _: jclass, id: jlong, input: jbyteArray, offset: jint, count: jint,
) -> jboolean {
    let Some(s) = transport::session(id) else { return 0; };
    if offset < 0 || count <= 0 || count as usize > transport::MAX_INPUT
        || offset as usize + count as usize > Env(env).len(input) { return 0; }
    let mut small = [0u8; 256];
    let mut large = Vec::new();
    let len = count as usize;
    let buf = if len <= small.len() { &mut small[..len] } else {
        if large.try_reserve_exact(len).is_err() { return 0; }
        large.resize(len, 0u8);
        large.as_mut_slice()
    };
    ((**env).GetByteArrayRegion.unwrap())(env, input, offset, count, buf.as_mut_ptr().cast());
    if ((**env).ExceptionCheck.unwrap())(env) != 0 { return 0; }
    s.enqueue(buf) as jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_ptyFinish(_: *mut JNIEnv, _: jclass, id: jlong) {
    if let Some(s) = transport::session(id) { s.finish(); }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_JNI_waitFor(
    _: *mut JNIEnv, _: jclass, pid: jint,
) -> jint {
    pty::zhiyu_wait_for(pid)
}

#[no_mangle]
pub extern "system" fn Java_com_termux_terminal_JNI_close(
    _: *mut JNIEnv, _: jclass, id: jlong,
) {
    transport::close(id);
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
    env: *mut JNIEnv, _: jclass, escape: jboolean, point: jint, control: jboolean,
    physical: jboolean, output: jbyteArray,
) -> jint {
    let Some(ch) = crate::keys::input(point, control != 0, physical != 0) else { return -1; };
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

/// Android bridge shared by interactive sessions and Runtime.exec background jobs.
#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_RuntimeEnvironment_normalize(
    env: *mut JNIEnv, _: jclass, input: jobjectArray,
) -> jobjectArray {
    let e = Env(env);
    let Some(values) = e.strings(input) else { e.throw(c"Invalid runtime environment"); return null_mut(); };
    let mut entries = std::collections::BTreeMap::new();
    for value in values {
        if let Some((key, value)) = value.to_string_lossy().split_once('=') {
            entries.insert(key.to_owned(), value.to_owned());
        }
    }
    let entries = crate::runtime_environment::normalize(entries);
    let jni = &**env;
    let class = (jni.FindClass.unwrap())(env, c"java/lang/String".as_ptr());
    if class.is_null() { return null_mut(); }
    let output = (jni.NewObjectArray.unwrap())(env, entries.len() as jsize, class, null_mut());
    (jni.DeleteLocalRef.unwrap())(env, class);
    if output.is_null() { return null_mut(); }
    for (index, (key, value)) in entries.iter().enumerate() {
        // NewString handles ordinary Unicode correctly (NewStringUTF expects modified UTF-8).
        let utf16: Vec<u16> = format!("{key}={value}").encode_utf16().collect();
        let value = (jni.NewString.unwrap())(env, utf16.as_ptr(), utf16.len() as jsize);
        if value.is_null() { return null_mut(); }
        (jni.SetObjectArrayElement.unwrap())(env, output, index as jsize, value);
        (jni.DeleteLocalRef.unwrap())(env, value);
        if (jni.ExceptionCheck.unwrap())(env) != 0 { return null_mut(); }
    }
    output
}

/// Android supplies LinkProperties only; validation and persistence live in Rust.
#[no_mangle]
pub unsafe extern "system" fn Java_com_termux_terminal_RuntimeEnvironment_updateDns(
    env: *mut JNIEnv, _: jclass, prefix: jstring, addresses: jobjectArray,
) -> jboolean {
    let e = Env(env);
    let (Some(prefix), Some(addresses)) = (e.string(prefix), e.strings(addresses)) else { return 0; };
    let addresses: Vec<_> = addresses.into_iter().map(|value| value.to_string_lossy().into_owned()).collect();
    crate::network::save_android_dns(std::path::Path::new(&prefix), &addresses).is_ok() as jboolean
}
