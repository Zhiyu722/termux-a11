package com.termux.terminal;

import junit.framework.TestCase;

/** Compare the migrated implementation against the original for every Unicode codepoint. */
public final class RustWidthParityTest extends TestCase {
    public void testAllUnicodeCodepoints() {
        for (int codepoint = 0; codepoint <= Character.MAX_CODE_POINT; codepoint++) {
            int expected = WcWidthReference.width(codepoint);
            int actual = WcWidth.width(codepoint);
            if (actual != expected)
                fail("Width changed at U+" + Integer.toHexString(codepoint) + ": " + actual + " != " + expected);
        }
    }
}
