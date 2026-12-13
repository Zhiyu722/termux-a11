/* JNI marshalling only. PTY and process lifecycle live in rust/termux-core. */
#include <jni.h>
#include <stdlib.h>
#include <string.h>

extern int zhiyu_create_subprocess(const char*, const char*, char* const*, char* const*, int*, int, int, int, int);
extern void zhiyu_set_pty_window_size(int, int, int, int, int);
extern void zhiyu_set_pty_utf8(int);
extern int zhiyu_wait_for(int);
extern void zhiyu_close(int);
extern int zhiyu_wcwidth(int);

#define UNUSED(x) x __attribute__((__unused__))

static int throw_runtime_exception(JNIEnv* env, const char* message) {
    if (!(*env)->ExceptionCheck(env)) {
        jclass type = (*env)->FindClass(env, "java/lang/RuntimeException");
        if (type) (*env)->ThrowNew(env, type, message);
    }
    return -1;
}

static void free_strings(char** strings) {
    if (!strings) return;
    for (char** s = strings; *s; ++s) free(*s);
    free(strings);
}

static char** copy_strings(JNIEnv* env, jobjectArray array) {
    jsize length = array ? (*env)->GetArrayLength(env, array) : 0;
    char** result = calloc((size_t)length + 1, sizeof(char*));
    if (!result) {
        throw_runtime_exception(env, "Cannot allocate subprocess arguments");
        return NULL;
    }
    for (jsize i = 0; i < length; ++i) {
        jstring value = (jstring)(*env)->GetObjectArrayElement(env, array, i);
        if (!value) {
            throw_runtime_exception(env, "Null subprocess argument");
            free_strings(result);
            return NULL;
        }
        const char* text = (*env)->GetStringUTFChars(env, value, NULL);
        if (text) {
            result[i] = strdup(text);
            (*env)->ReleaseStringUTFChars(env, value, text);
        }
        (*env)->DeleteLocalRef(env, value);
        if (!result[i]) {
            throw_runtime_exception(env, "Cannot copy subprocess argument");
            free_strings(result);
            return NULL;
        }
    }
    return result;
}

JNIEXPORT jint JNICALL Java_com_termux_terminal_JNI_createSubprocess(
    JNIEnv* env, jclass UNUSED(clazz), jstring command, jstring cwd,
    jobjectArray arguments, jobjectArray environment, jintArray process_id,
    jint rows, jint columns, jint width, jint height) {
    if (!command || !cwd || !process_id || (*env)->GetArrayLength(env, process_id) < 1)
        return throw_runtime_exception(env, "Missing subprocess command, directory or pid output");
    char** argv = copy_strings(env, arguments);
    if (!argv) return -1;
    char** envp = copy_strings(env, environment);
    if (!envp) { free_strings(argv); return -1; }
    const char* cmd = (*env)->GetStringUTFChars(env, command, NULL);
    const char* dir = cmd ? (*env)->GetStringUTFChars(env, cwd, NULL) : NULL;
    int pid = 0;
    int fd = -1;
    if (cmd && dir)
        fd = zhiyu_create_subprocess(cmd, dir, argv, envp, &pid, rows, columns, width, height);
    if (dir) (*env)->ReleaseStringUTFChars(env, cwd, dir);
    if (cmd) (*env)->ReleaseStringUTFChars(env, command, cmd);
    free_strings(argv);
    free_strings(envp);
    if (fd < 0) return throw_runtime_exception(env, "Rust terminal core could not create the subprocess");
    jint java_pid = pid;
    (*env)->SetIntArrayRegion(env, process_id, 0, 1, &java_pid);
    return fd;
}

JNIEXPORT void JNICALL Java_com_termux_terminal_JNI_setPtyWindowSize(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint fd, jint rows, jint cols, jint width, jint height) {
    zhiyu_set_pty_window_size(fd, rows, cols, width, height);
}

JNIEXPORT void JNICALL Java_com_termux_terminal_JNI_setPtyUTF8Mode(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint fd) { zhiyu_set_pty_utf8(fd); }

JNIEXPORT jint JNICALL Java_com_termux_terminal_JNI_waitFor(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint pid) { return zhiyu_wait_for(pid); }

JNIEXPORT void JNICALL Java_com_termux_terminal_JNI_close(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint fd) { zhiyu_close(fd); }

JNIEXPORT jint JNICALL Java_com_termux_terminal_JNI_wcWidth(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint codepoint) { return zhiyu_wcwidth(codepoint); }

extern long long zhiyu_row_set_char(unsigned short*, size_t, long long*, size_t,
    size_t, _Bool, int, int, long long);
JNIEXPORT jlong JNICALL Java_com_termux_terminal_JNI_rowSetChar(
    JNIEnv* env, jclass UNUSED(clazz), jcharArray text_array, jlongArray styles_array,
    jint used, jboolean complex, jint column, jint point, jlong style) {
    if (!text_array || !styles_array || used < 0) return -4;
    jsize capacity = (*env)->GetArrayLength(env, text_array);
    jsize columns = (*env)->GetArrayLength(env, styles_array);
    jchar* text = (*env)->GetPrimitiveArrayCritical(env, text_array, NULL);
    if (!text) return -4;
    jlong* styles = (*env)->GetPrimitiveArrayCritical(env, styles_array, NULL);
    if (!styles) {
        (*env)->ReleasePrimitiveArrayCritical(env, text_array, text, 0);
        return -4;
    }
    jlong result = zhiyu_row_set_char(text, (size_t)capacity, (long long*)styles,
        (size_t)columns, (size_t)used, complex != 0, column, point, style);
    (*env)->ReleasePrimitiveArrayCritical(env, styles_array, styles, 0);
    (*env)->ReleasePrimitiveArrayCritical(env, text_array, text, 0);
    return result;
}

extern int zhiyu_row_lookup(const unsigned short*, size_t, size_t, size_t, int, _Bool);
JNIEXPORT jint JNICALL Java_com_termux_terminal_JNI_rowLookup(
    JNIEnv* env, jclass UNUSED(clazz), jcharArray array, jint used, jint columns,
    jint column, jboolean wide) {
    if (!array || used < 0 || columns < 0) return -1;
    jsize capacity = (*env)->GetArrayLength(env, array);
    const jchar* text = (*env)->GetPrimitiveArrayCritical(env, array, NULL);
    if (!text) return -4;
    jint result = zhiyu_row_lookup(text, (size_t)capacity, (size_t)used,
        (size_t)columns, column, wide != 0);
    (*env)->ReleasePrimitiveArrayCritical(env, array, (void*)text, JNI_ABORT);
    return result;
}

extern long long zhiyu_row_copy(unsigned short*, size_t, long long*, size_t,
    size_t, _Bool, const unsigned short*, size_t, size_t, size_t,
    const long long*, _Bool, int, int, int);
JNIEXPORT jlong JNICALL Java_com_termux_terminal_JNI_rowCopy(
    JNIEnv* env, jclass UNUSED(clazz), jcharArray text_array, jlongArray styles_array,
    jint used, jboolean complex, jcharArray source_array, jint source_used,
    jint source_columns, jlongArray source_styles_array, jboolean source_complex,
    jint from, jint to, jint destination) {
    if (!text_array || !styles_array || !source_array || used < 0 || source_used < 0
        || source_columns < 0 || (*env)->IsSameObject(env, text_array, source_array)
        || (source_styles_array && (*env)->IsSameObject(env, styles_array, source_styles_array))) return -1;
    jsize capacity = (*env)->GetArrayLength(env, text_array);
    jsize columns = (*env)->GetArrayLength(env, styles_array);
    jsize source_capacity = (*env)->GetArrayLength(env, source_array);
    if (source_styles_array && (*env)->GetArrayLength(env, source_styles_array) != source_columns) return -1;
    jlong result = -4;
    jchar* text = (*env)->GetPrimitiveArrayCritical(env, text_array, NULL);
    if (!text) return result;
    jlong* styles = (*env)->GetPrimitiveArrayCritical(env, styles_array, NULL);
    if (!styles) goto release_text;
    jchar* source = (*env)->GetPrimitiveArrayCritical(env, source_array, NULL);
    if (!source) goto release_styles;
    jlong* source_styles = source_styles_array ? (*env)->GetPrimitiveArrayCritical(env, source_styles_array, NULL) : NULL;
    if (!source_styles_array || source_styles) {
        result = zhiyu_row_copy(text, capacity, (long long*)styles, columns, used,
            complex != 0, source, source_capacity, source_used, source_columns,
            (const long long*)source_styles, source_complex != 0, from, to, destination);
    }
    if (source_styles) (*env)->ReleasePrimitiveArrayCritical(env, source_styles_array, source_styles, JNI_ABORT);
    (*env)->ReleasePrimitiveArrayCritical(env, source_array, source, JNI_ABORT);
release_styles:
    (*env)->ReleasePrimitiveArrayCritical(env, styles_array, styles, 0);
release_text:
    (*env)->ReleasePrimitiveArrayCritical(env, text_array, text, 0);
    return result;
}

extern unsigned long long zhiyu_utf8_step(unsigned int, unsigned char);
JNIEXPORT jlong JNICALL Java_com_termux_terminal_JNI_utf8Step(
    JNIEnv* UNUSED(env), jclass UNUSED(clazz), jint state, jbyte input) {
    return (jlong)zhiyu_utf8_step((unsigned int)state, (unsigned char)input);
}
