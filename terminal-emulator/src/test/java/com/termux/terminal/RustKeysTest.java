package com.termux.terminal;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import junit.framework.TestCase;

public final class RustKeysTest extends TestCase {
    public void testKeyCodesAndModes() {
        for (int modes = 0; modes < 4; modes++) {
            boolean cursor = (modes & 1) != 0, keypad = (modes & 2) != 0;
            for (int key = 0; key <= 400; key++) {
                for (int bits = 0; bits < 32; bits++) {
                    int mode = (bits << 28) | (bits >>> 4);
                    assertEquals("key=" + key + " mode=" + mode + " app=" + modes,
                        KeyHandlerReference.getCode(key, mode, cursor, keypad),
                        KeyHandler.getCode(key, mode, cursor, keypad));
                }
            }
            for (String cap : KeyHandlerReference.TERMCAP_TO_KEYCODE.keySet()) {
                assertEquals(cap, KeyHandlerReference.getCodeFromTermcap(cap, cursor, keypad),
                    KeyHandler.getCodeFromTermcap(cap, cursor, keypad));
            }
            assertNull(KeyHandler.getCodeFromTermcap(null, cursor, keypad));
            assertNull(KeyHandler.getCodeFromTermcap("??", cursor, keypad));
        }
    }

    public void testClipboardAndMouse() {
        assertNull(JNI.paste("\033\u0080\u009f", false));
        assertEquals("\033[200~中\r文\r\r😀\033[201~",
            new String(JNI.paste("中\r\033\n文\n\n😀", true), StandardCharsets.UTF_8));
        assertNull(JNI.mouse(32, 5, 5, true, 80, 24, false, true));
        assertNull(JNI.mouse(0, 224, 1, true, 300, 24, true, false));
        assertEquals("\033[<32;300;1m", new String(JNI.mouse(32, 999, -10, false, 300, 24, true, true),
            StandardCharsets.US_ASCII));
        assertTrue(Arrays.equals(new byte[]{27, '[', 'M', 35, -1, -1},
            JNI.mouse(0, 223, 223, false, 300, 300, false, false)));
    }

    private static String character(int point, boolean alt, boolean ctrl, boolean physical) {
        byte[] buf = new byte[5];
        int size = JNI.encodeInput(alt, point, ctrl, physical, buf);
        return new String(buf, 0, size, StandardCharsets.UTF_8);
    }

    public void testHardwareAndComposedInput() {
        assertEquals("~", character(0x02dc, false, false, true));
        assertEquals("\u02dc", character(0x02dc, false, false, false));
        assertEquals("\u0060", character(0x02cb, false, false, true));
        assertEquals("^", character(0x02c6, false, false, true));
        assertEquals("中", character('中', false, false, true));
        assertEquals("\033😀", character(0x1f600, true, false, false));
    }

    public void testControlCombinations() {
        assertEquals("\033\003", character('C', true, true, true));
        assertEquals("\003", character('c', false, true, false));
        assertEquals("\000", character(' ', false, true, true));
        assertEquals("\033", character('[', false, true, true));
        assertEquals("\037", character('/', false, true, true));
        assertEquals("\177", character('8', false, true, true));
    }

    public void testEncodedInput() {
        byte[] buf = new byte[5];
        for (int point : new int[]{0, 27, 127, 128, 2047, 2048, 0x4e2d, 0xd7ff, 0xe000, 65535, 65536, 0x1f600, 0x10ffff}) {
            for (boolean escape : new boolean[]{true, false}) {
                int size = JNI.encodeInput(escape, point, false, false, buf);
                String expected = (escape ? "\033" : "") + new String(Character.toChars(point));
                assertTrue(Arrays.equals(expected.getBytes(StandardCharsets.UTF_8), Arrays.copyOf(buf, size)));
            }
        }
        for (int point : new int[]{-1, 0xd800, 0xdfff, 0x110000}) assertEquals(-1, JNI.encodeInput(false, point, false, false, buf));
        assertEquals(-1, JNI.encodeInput(true, 0x1f600, false, false, new byte[4]));
    }
}
