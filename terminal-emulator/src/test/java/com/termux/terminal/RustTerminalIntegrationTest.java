package com.termux.terminal;

import java.nio.charset.StandardCharsets;

/** Exercises the Rust VT engine through the same public Java adapter used by the app. */
public final class RustTerminalIntegrationTest extends TerminalTestCase {

    public void testMixedChineseAndTerminalEventsAcrossByteBoundaries() {
        withTerminalSized(12, 4);
        appendOneByteAtATime("\033]0;Zhiyu测试\007中文\r\n\033[2;4H\007");

        assertEquals("Zhiyu测试", mTerminal.getTitle());
        assertEquals(1, mOutput.bellsRung);
        assertLineIs(0, "中文        ");
        assertLineIs(1, "            ");
        assertCursorAt(1, 3);
        assertInvariants();

        enterString("\033[?1049h");
        assertCursorAt(1, 3);
        enterString("ALT");
        assertLineIs(0, "            ");
        assertLineIs(1, "   ALT      ");
        assertCursorAt(1, 6);
        enterString("\033[?1049l");

        assertFalse(mTerminal.isAlternateBufferActive());
        assertEquals("Zhiyu测试", mTerminal.getTitle());
        assertLineIs(0, "中文        ");
        assertLineIs(1, "            ");
        assertCursorAt(1, 3);
        assertInvariants();
    }

    private void appendOneByteAtATime(String text) {
        byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        for (byte value : bytes) mTerminal.append(new byte[] {value}, 1);
    }
}
