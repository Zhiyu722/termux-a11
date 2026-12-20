package com.termux.terminal;

/**
 * Terminal engine entry points implemented in rust/termux-core/src/jni.rs.
 */
final class JNI {

    static {
        System.loadLibrary("termux");
    }

    /**
     * Create a subprocess. Differs from {@link ProcessBuilder} in that a pseudoterminal is used to communicate with the
     * subprocess.
     * <p/>
     * Callers are responsible for calling {@link #close(long)} on the returned session handle.
     *
     * @param cmd       The command to execute
     * @param cwd       The current working directory for the executed command
     * @param args      An array of arguments to the command
     * @param envVars   An array of strings of the form "VAR=value" to be added to the environment of the process
     * @param processId A one-element array to which the process ID of the started process will be written.
     * @return an opaque handle to the Rust PTY. Only the child uses the slave as stdin/stdout/stderr.
     */
    static native long createSubprocess(String cmd, String cwd, String[] args, String[] envVars, int[] processId, int rows, int columns, int cellWidth, int cellHeight);

    static native void setPtyWindowSize(long handle, int rows, int cols, int cellWidth, int cellHeight);
    static native int ptyRead(long handle, byte[] output);
    static native boolean ptyWrite(long handle, byte[] input, int offset, int count);
    static native void ptyFinish(long handle);

    /**
     * Causes the calling thread to wait for the process associated with the receiver to finish executing.
     *
     * @return if >= 0, the exit status of the process. If < 0, the terminating signal negated. Stopped/continued children remain waiting.
     */
    public static native int waitFor(int processId);

    /** Release the PTY once pending operations have finished. */
    static native void close(long handle);

    static native String keyCode(int keyCode, int mode, boolean cursor, boolean keypad);

    static native String termcap(String name, boolean cursor, boolean keypad);

    static native byte[] mouse(int button, int column, int row, boolean pressed, int columns,
        int rows, boolean motion, boolean sgr);

    static native byte[] paste(String input, boolean bracketed);

    static native int encodeInput(boolean escape, int point, boolean control, boolean physical, byte[] output);

    static native long decodeUtf8(int state, byte[] input, int offset, int count, int[] output);

    public static native long utf8Step(int state, byte input);

    static native long engineNew(long main, long alt, int cellWidth, int cellHeight);
    static native void engineDrop(long id);
    static native boolean engineResize(long id, int cols, int rows, int cellWidth, int cellHeight);
    static native int engineForeground(long id, long pty, int shellPid);
    static native void engineReset(long id);
    static native void engineDec(long id, boolean enabled, int mode);
    static native void engineImage(long id, int lines, int newColumn);
    static native int engineProcess(long id, int[] input, int offset, int count, int[] snapshot);
    static native Object engineEvent(long id, int[] meta, int[] palette, int[] defaults);
    static native int parseColor(String spec);

    static native long screenNew(int columns, int rows, int limit);
    static native void screenDrop(long id);
    static native int screenHistory(long id, boolean clear);
    static native long screenLine(long id, int y, char[] text, long[] styles, byte[] widths);
    static native boolean screenWrap(long id, int row, int set);
    static native long screenStyle(long id, int row, int column);
    static native boolean screenSet(long id, int x, int y, int ch, long style);
    static native boolean screenFill(long id, int x, int y, int w, int h, int ch, long style);
    static native boolean screenCopy(long id, int x, int y, int w, int h, int dx, int dy);
    static native boolean screenScroll(long id, int top, int bottom, long style);
    static native void screenEffects(long id, int bits, boolean enable, boolean reverse, boolean rect,
        int lm, int rm, int top, int left, int bottom, int right);
    static native String screenText(long id, int x1, int y1, int x2, int y2, boolean join, boolean full, boolean word);
    static native int[] screenBitmaps(long id);
    static native long screenResize(long id, int columns, int rows, int limit, int x, int y, long style, boolean alt);

    public static native int wcWidth(int codePoint);

    public static native long rowCopy(char[] text, long[] styles, int used, boolean complex,
        char[] source, int sourceUsed, int sourceColumns, long[] sourceStyles,
        boolean sourceComplex, int from, int to, int destination);

    public static native int rowLookup(char[] text, int used, int columns, int column, boolean wide);

    public static native long rowSetChar(char[] text, long[] styles, int used,
        boolean complex, int column, int codePoint, long style);

}
