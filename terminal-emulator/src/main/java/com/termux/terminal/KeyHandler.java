package com.termux.terminal;

/** Android adapter for key translation in the Rust terminal engine. */
public final class KeyHandler {

    public static final int KEYMOD_ALT = 0x80000000;
    public static final int KEYMOD_CTRL = 0x40000000;
    public static final int KEYMOD_SHIFT = 0x20000000;
    public static final int KEYMOD_NUM_LOCK = 0x10000000;

    static String getCodeFromTermcap(String termcap, boolean cursorApp, boolean keypadApp) {
        return JNI.termcap(termcap, cursorApp, keypadApp);
    }

    public static String getCode(int keyCode, int keyMode, boolean cursorApp, boolean keypadApp) {
        return JNI.keyCode(keyCode, keyMode, cursorApp, keypadApp);
    }
}
