package com.termux.terminal;

/** Android bridge; the runtime environment policy is maintained in Rust. */
public final class RuntimeEnvironment {
    private RuntimeEnvironment() {}
    static { System.loadLibrary("termux"); }
    public static native boolean updateDns(String prefix, String[] addresses);
    public static native String[] normalize(String[] environment);
}
